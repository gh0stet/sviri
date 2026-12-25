//! Runs next to the player: keeps the saved queue up to date and counts plays.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use music_core::{Library, PlayCounter, Queue};
use music_player::{Event, Item, ItemId, Player, Repeat, State, Status};
use music_sync::control::Stage;

use crate::autoplay::{Autoplay, Source, tracks_of};
use crate::stage::{guest, guest_key};

/// How often the position is saved while music plays. A crash costs no more than this.
const POSITION_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// Loads the queue of the last session into a new player, stopped where it was.
pub fn restore(library: &Library, player: &Player, autoplay: &Autoplay) -> Result<()> {
    let Some(queue) = library.load_queue()? else { return Ok(()) };
    let paths = |tracks: &[i64]| -> Result<Vec<PathBuf>> {
        Ok(library.tracks(tracks)?.into_iter().map(|t| t.path.into()).collect())
    };
    let shuffle = queue.shuffle.map(|order| order.into_iter().map(|index| index as usize).collect());
    let position = std::time::Duration::from_millis(queue.position_ms.max(0) as u64);
    let (tracks, picked) = (paths(&queue.tracks)?, paths(&queue.autoplay)?);
    autoplay.start(player, Source { name: queue.source, mix: queue.mix }, || {
        let items = player.restore(tracks, shuffle, queue.current as usize, position)?;
        player.add_autoplay(picked)?;
        Ok(items)
    })
}

#[derive(Default)]
pub struct Session {
    plays: PlayCounter,
    /// Set instead of a track while the song is only on a phone.
    guest: Option<String>,
    /// The queue has changed since it was saved.
    unsaved: bool,
    /// Where each item is in the saved queue.
    saved_at: HashMap<ItemId, u32>,
    last_state: Option<(State, Option<ItemId>)>,
    position_saved: Option<Instant>,
}

impl Session {
    /// Returns whether a play was counted.
    pub fn on_event(&mut self, library: &Library, stage: &Stage, status: &Status, event: &Event) -> bool {
        let counted = self.count(library, stage, status);
        match event {
            Event::QueueChanged => self.unsaved = true,
            Event::TrackStarted(item) => {
                self.guest = None;
                if let Some(song) = guest(Some(stage), &item.path) {
                    self.guest = guest_key(&item.path).map(str::to_owned);
                    self.plays.start(0, song.duration_ms);
                } else if let Some(track) = item.path.to_str().and_then(|path| library.track_at(path).ok()?) {
                    self.plays.start(track.id, track.duration_ms);
                } else {
                    self.plays.stop();
                }
            }
            _ => {}
        }
        counted
    }

    /// Call this when there has been no event for a moment. Returns whether a play was counted.
    pub fn on_quiet(
        &mut self,
        library: &Library,
        stage: &Stage,
        player: &Player,
        autoplay: &Autoplay,
        status: &Status,
    ) -> bool {
        let counted = self.count(library, stage, status);
        // Not after every event: dragging an item around or adding an album causes many at once.
        // A failure costs the saved queue and not the music, and the next change tries again.
        if std::mem::take(&mut self.unsaved) {
            self.saved_at = save_queue(library, player, autoplay, status).unwrap_or_default();
        }
        let state = (status.state, status.current.as_ref().map(|item| item.id));
        let due = status.state == State::Playing
            && self.position_saved.is_none_or(|saved| saved.elapsed() >= POSITION_EVERY);
        if (due || self.last_state != Some(state))
            && let Some(index) = state.1.and_then(|id| self.saved_at.get(&id))
        {
            let _ = library.save_queue_position(*index, status.position.as_millis() as i64);
            self.last_state = Some(state);
            self.position_saved = Some(Instant::now());
        }
        counted
    }

    fn count(&mut self, library: &Library, stage: &Stage, status: &Status) -> bool {
        let Some(track) = self.plays.tick(status.state == State::Playing, Instant::now()) else {
            return false;
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        if let Some(song) = &self.guest {
            // The phone keeps count of its own songs.
            stage.played(song, now);
            return false;
        }
        library.record_play(track, now).is_ok()
    }
}

/// Saves the queue without the files that are not in the library. Returns where each item is in
/// what was saved.
fn save_queue(
    library: &Library,
    player: &Player,
    autoplay: &Autoplay,
    status: &Status,
) -> Result<HashMap<ItemId, u32>> {
    let snapshot = player.snapshot();
    let mut tracks = Vec::with_capacity(snapshot.items.len());
    let mut saved_at = HashMap::with_capacity(snapshot.items.len());
    for item in &snapshot.items {
        if let Some(track) = track_id(library, item)? {
            saved_at.insert(item.id, tracks.len() as u32);
            tracks.push(track);
        }
    }
    // Songs opened from a folder that is not in the library. They must not cost the user the queue
    // that they had before.
    if tracks.is_empty() && !snapshot.items.is_empty() {
        return Ok(saved_at);
    }
    let index = |i: usize| snapshot.items.get(i).and_then(|item| saved_at.get(&item.id)).copied();
    let current = snapshot.current.and_then(index);
    let Source { name, mix } = autoplay.info().source;
    library.save_queue(&Queue {
        tracks,
        autoplay: tracks_of(library, &snapshot.autoplay)?,
        source: name,
        mix,
        shuffle: snapshot.shuffle.map(|order| order.into_iter().filter_map(index).collect()),
        current: current.unwrap_or(0),
        position_ms: if current.is_some() { status.position.as_millis() as i64 } else { 0 },
        repeat: match status.repeat {
            Repeat::Off => music_core::Repeat::Off,
            Repeat::All => music_core::Repeat::All,
            Repeat::One => music_core::Repeat::One,
        },
    })?;
    Ok(saved_at)
}

fn track_id(library: &Library, item: &Item) -> Result<Option<i64>> {
    let Some(path) = item.path.to_str() else { return Ok(None) };
    Ok(library.track_at(path)?.map(|track| track.id))
}
