//! Keeps the queue going with songs from the library once the user's own are through.

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use music_core::{Library, MixFilter};
use music_player::{Item, ItemId, Player, Repeat};

/// Autoplay picks more when fewer than this are left, so that the user can always see what comes.
const FEWEST: usize = 10;
const MOST: usize = 25;
/// How many songs of a long list say what the rest of it is like.
const SEEDS: usize = 60;

#[derive(Default)]
pub struct Autoplay(Mutex<State>);

/// What the queue was started from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    /// The name of an album, a playlist, a song and so on. Can be empty.
    pub name: String,
    /// It was started from a single song, and all that follows is like that song.
    pub mix: bool,
}

/// What the screen says about autoplay.
#[derive(Clone, Default)]
pub struct Info {
    pub source: Source,
    /// What [`MixFilter::Similar`] stands for: a genre, or a folder if the songs name none.
    pub topic: String,
}

#[derive(Default)]
struct State {
    on: bool,
    /// On for this queue only, because somebody asked for a mix.
    on_for_now: bool,
    filter: MixFilter,
    info: Info,
    /// `info` has its topic, or there is none.
    topic_known: bool,
    /// The items that `info` is about. Others were queued by a phone or from Explorer, which do not
    /// say what they are.
    items: Range<u64>,
    /// Songs the user took out of what autoplay has picked.
    rejected: HashSet<i64>,
    /// The first and last item when there was nothing left to pick. Until that changes, looking again
    /// is of no use.
    exhausted: Option<(ItemId, ItemId)>,
    /// The user has put work into the queue, and would miss it.
    edited: bool,
}

impl State {
    /// The songs that say what should follow.
    fn seeds(&self, own: &[i64]) -> Vec<i64> {
        match self.info.source.mix {
            true => own.iter().take(1).copied().collect(),
            false => own.iter().step_by(own.len().div_ceil(SEEDS).max(1)).copied().collect(),
        }
    }

    fn set_topic(&mut self, library: &Library, own: &[i64]) -> Result<()> {
        self.info.topic = match self.seeds(own).first() {
            Some(seed) => library.mix_topic(*seed)?.unwrap_or_default(),
            None => String::new(),
        };
        self.topic_known = true;
        Ok(())
    }
}

impl Autoplay {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_on(&self, on: bool) {
        let mut state = self.state();
        state.on = on;
        state.on_for_now = false;
        state.exhausted = None;
    }

    /// Goes on after this queue even if autoplay is off.
    pub fn set_on_for_now(&self) {
        self.state().on_for_now = true;
    }

    /// Replaces what autoplay has picked so far.
    pub fn set_filter(&self, filter: MixFilter, player: &Player) {
        let mut state = self.state();
        state.filter = filter;
        state.exhausted = None;
        player.clear_autoplay();
        player.snapshot();
    }

    pub fn filter(&self) -> MixFilter {
        self.state().filter
    }

    /// `replace` replaces the queue and returns the new items. Nothing is picked for them before it is
    /// known what they are.
    pub fn start(
        &self,
        player: &Player,
        source: Source,
        replace: impl FnOnce() -> Result<Vec<ItemId>>,
    ) -> Result<()> {
        let mut state = self.state();
        let items = replace()?;
        // Until the player has published them, `fill` would take the old queue for a new one.
        player.snapshot();
        let ids = |id: &ItemId| u64::from(*id);
        let on = state.on;
        *state = State {
            on,
            info: Info { source, topic: String::new() },
            items: items.first().map_or(0..0, |first| ids(first)..ids(first) + items.len() as u64),
            ..State::default()
        };
        Ok(())
    }

    pub fn info(&self) -> Info {
        self.state().info.clone()
    }

    /// Takes an item out of the queue, and does not bring its song back.
    pub fn remove(&self, library: &Library, player: &Player, item: ItemId) {
        let (queue, own) = player.queue_and_own();
        if let Some(index) = queue.iter().position(|other| other.id == item) {
            if let Ok(tracks) = tracks_of(library, &queue[index..=index]) {
                self.state().rejected.extend(tracks);
            }
            if index < own {
                self.edited();
            }
        }
        player.remove(item);
    }

    pub fn edited(&self) {
        self.state().edited = true;
    }

    pub fn is_edited(&self) -> bool {
        self.state().edited
    }

    /// Brings the end of the queue up to date. Cheap when there is nothing to do.
    pub fn fill(&self, library: &Library, player: &Player) -> Result<()> {
        let mut state = self.state();
        let (queue, own) = player.queue_and_own();
        let (Some(first), Some(last)) = (queue.first(), queue.last()) else { return Ok(()) };
        let missing = MOST.saturating_sub(queue.len() - own);
        if !(state.on || state.on_for_now) || player.status().repeat == Repeat::All {
            if own < queue.len() {
                player.clear_autoplay();
            }
            return Ok(());
        }
        if queue.len() - own >= FEWEST || state.exhausted == Some((first.id, last.id)) {
            // A queue from the last session comes with its songs, but without this.
            if !state.topic_known {
                let own = tracks_of(library, &queue[..own])?;
                state.set_topic(library, &own)?;
            }
            return Ok(());
        }
        // Still what the user started, or something that a phone or Explorer has put there?
        if !queue.iter().any(|item| state.items.contains(&u64::from(item.id))) {
            let on = state.on;
            *state = State { on, items: u64::from(first.id)..u64::from(last.id) + 1, ..State::default() };
        }

        // Asks the player, because the published queue can be older than its last change.
        let queue = player.snapshot();
        let own = tracks_of(library, &queue.items)?;
        let seeds = state.seeds(&own);
        let mut exclude: HashSet<i64> = own.iter().copied().collect();
        exclude.extend(tracks_of(library, &queue.autoplay)?);
        exclude.extend(&state.rejected);
        let picks = library.mix(&seeds, &exclude, state.filter, missing)?;
        state.set_topic(library, &own)?;
        if picks.len() < missing {
            let last = queue.autoplay.last().or(queue.items.last());
            state.exhausted = last.map(|last| (first.id, last.id));
        }
        let paths: Vec<PathBuf> = library.tracks(&picks)?.into_iter().map(|t| t.path.into()).collect();
        if !paths.is_empty() {
            let ids = player.add_autoplay(paths)?;
            if state.exhausted.is_some() {
                state.exhausted = ids.last().map(|last| (first.id, *last));
            }
            // Until the player has published them, the next call would add more.
            player.snapshot();
        }
        Ok(())
    }
}

/// Ids of the items that are in the library.
pub fn tracks_of(library: &Library, items: &[Item]) -> Result<Vec<i64>> {
    let mut tracks = Vec::with_capacity(items.len());
    for path in items.iter().filter_map(|item| item.path.to_str()) {
        tracks.extend(library.track_at(path)?.map(|track| track.id));
    }
    Ok(tracks)
}
