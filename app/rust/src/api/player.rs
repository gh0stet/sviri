use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result};
use flutter_rust_bridge::frb;
use music_core::{Library, MixFilter as CoreFilter};
use music_player::{
    Config, Event, GainMode, Item, ItemId, Player, Repeat, ReplayGain, Snapshot, State, Status,
};
use music_sync::control::Stage;

use super::library::{MusicLibrary, TrackPlace, TrackRow, row};
use super::tags::TagChanges;
use crate::autoplay::{Autoplay, Source};
use crate::frb_generated::StreamSink;
use crate::media_keys::MediaKeys;
use crate::open_file::{self, OtherSongs, file_name};
use crate::session::{self, Session};
use crate::stage::{self, Controlled};
use crate::stay_awake::{self, StayAwake};

/// How often the player's state is looked at when there are no events.
const TICK: Duration = Duration::from_millis(500);

pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

pub enum PlayerRepeat {
    Off,
    All,
    One,
}

/// What autoplay picks from.
pub enum MixFilter {
    All,
    /// Rated with 4 stars or more, or played often.
    Favourites,
    RarelyPlayed,
    /// The genre or folder in [`QueueInfo::topic`].
    Similar,
}

pub struct QueueInfo {
    /// How many of the items are the user's own. The ones behind them are from autoplay.
    pub own: u32,
    /// What the queue was started from, such as the name of an album. Can be empty.
    pub source: String,
    /// It was started from a single song, which `source` names.
    pub mix: bool,
    pub filter: MixFilter,
    /// The genre of the songs, or their folder if they name none. Empty when not known.
    pub topic: String,
}

/// A queue that was replaced, and what it takes to put it back.
struct Replaced {
    queue: Snapshot,
    source: Source,
    position: Duration,
    playing: bool,
}

/// What songs with ReplayGain tags are made equally loud by.
pub enum Levelling {
    Off,
    Track,
    /// Quiet songs of an album stay quiet.
    Album,
}

pub struct PlayerUpdate {
    pub state: PlayState,
    /// The selected track, also while stopped. Missing if it is not in the library, and its id is 0
    /// if it is only on a phone.
    pub track: Option<TrackRow>,
    /// The selected song if it is not in the library.
    pub other_song: Option<OtherSong>,
    pub volume: f64,
    pub muted: bool,
    pub repeat: PlayerRepeat,
    pub shuffle: bool,
    /// Id in the queue of the selected track.
    pub queue_item: Option<i64>,
    /// The queue has other items than before, or another order.
    pub queue_changed: bool,
    /// The tags, ratings or play counts of tracks may differ from what was sent before.
    pub tracks_changed: bool,
    /// Ids of the phones that are connected and can control this player.
    pub phones: Vec<String>,
    /// Why a track or the sound device just failed.
    pub error: Option<String>,
}

/// A song that was opened from outside the library.
#[derive(Clone)]
pub struct OtherSong {
    pub title: String,
    pub artist: String,
    pub album: String,
}

pub struct PlayerPosition {
    pub position_ms: i64,
    /// Missing for a moment while a track is being opened.
    pub duration_ms: Option<i64>,
}

/// Playback on desktop. Phones use the player of the system instead.
#[frb(opaque)]
pub struct DesktopPlayer {
    player: Arc<Player>,
    library: Arc<Library>,
    events: Mutex<Option<Receiver<Event>>>,
    tags_edited: Arc<AtomicBool>,
    keep_screen_on: Arc<AtomicBool>,
    opened_with_file: bool,
    /// Where phones find this player.
    pub(crate) stage: Arc<Stage>,
    phones_changed: Arc<AtomicBool>,
    autoplay: Arc<Autoplay>,
    replaced: Mutex<Option<Replaced>>,
    waveforms: Waveforms,
}

struct Waveforms {
    libmpv: Option<PathBuf>,
    /// Where the samples are while they are read.
    temp: PathBuf,
    /// Goes up with every song that is asked for, so that the ones before it stop.
    asked: AtomicU64,
    one_at_a_time: Mutex<()>,
}

impl Drop for DesktopPlayer {
    fn drop(&mut self) {
        // The server that shares the stage may live on, and must not keep the music playing.
        self.stage.set_player(None);
    }
}

impl DesktopPlayer {
    /// Starts with the queue of the last session, stopped where it was. If the app was started to
    /// play a file, that already plays and this takes it over.
    ///
    /// `data_dir` is where songs of phones are kept while they play. `name` is what phones show
    /// for this computer. `libmpv` is only for tests. Without it, the library that ships with the app is used.
    /// `silent` plays without a sound device, also for tests.
    pub fn open(
        library: &MusicLibrary,
        data_dir: String,
        name: String,
        libmpv: Option<String>,
        silent: bool,
    ) -> Result<DesktopPlayer> {
        let autoplay = Arc::new(Autoplay::default());
        let libmpv = libmpv.map(PathBuf::from);
        let waveforms = Waveforms {
            libmpv: libmpv.clone(),
            temp: Path::new(&data_dir).join("waveform.tmp"),
            asked: AtomicU64::new(0),
            one_at_a_time: Mutex::default(),
        };
        let (started, opened_with_file) = open_file::take_or_start(|| {
            let started = open_file::start(Config {
                library: libmpv,
                mpv_options: if silent { vec![("ao".into(), "null".into())] } else { vec![] },
                ..Config::default()
            })?;
            // An unreadable queue must not keep the app from starting.
            let _ = session::restore(&library.library, &started.player, &autoplay);
            Ok(started)
        })?;
        let (player, library) = (started.player, library.library.clone());
        let phones_changed = Arc::new(AtomicBool::new(false));
        let changed = phones_changed.clone();
        let songs = Path::new(&data_dir).join("from-phones");
        let stage =
            Stage::new(library.clone(), &name, &songs, move || changed.store(true, Ordering::Relaxed))?;
        let _ = started.stage.set(Arc::downgrade(&stage));
        stage.set_player(Some(Arc::new(Controlled {
            player: player.clone(),
            library: library.clone(),
            stage: Arc::downgrade(&stage),
        })));
        Ok(Self {
            player,
            library,
            events: Mutex::new(Some(started.events)),
            tags_edited: Arc::default(),
            keep_screen_on: Arc::default(),
            opened_with_file,
            stage,
            phones_changed,
            autoplay,
            replaced: Mutex::default(),
            waveforms,
        })
    }

    /// Whether the app was started to play a file.
    #[frb(sync, getter)]
    pub fn opened_with_file(&self) -> bool {
        self.opened_with_file
    }

    /// Sends the state now and after every change. Can be called once.
    pub fn updates(&self, updates: StreamSink<PlayerUpdate>) -> Result<()> {
        let events = self.events.lock().unwrap_or_else(PoisonError::into_inner).take();
        let events = events.context("the player's updates are already being followed")?;
        let mut other_songs = OtherSongs::default();
        // The app has just set the volume and so on. Without waiting for that, it would hear the
        // old values.
        self.player.snapshot();
        let first = update(&self.library, &self.stage, &mut other_songs, self.player.status(), None);
        let _ = updates.add(first);
        let library = self.library.clone();
        let tags_edited = self.tags_edited.clone();
        let keep_screen_on = self.keep_screen_on.clone();
        let autoplay = self.autoplay.clone();
        let (stage, phones_changed) = (Arc::downgrade(&self.stage), self.phones_changed.clone());
        // Weak, because the loop below ends when the player is dropped.
        let player = Arc::downgrade(&self.player);
        // Not on the bridge's own threads: there are only a few, and this one never finishes.
        std::thread::Builder::new().name("player-events".into()).spawn(move || {
            let mut media_keys = MediaKeys::new(player.clone());
            let mut awake = StayAwake::new();
            let mut session = Session::default();
            loop {
                let event = match events.recv_timeout(TICK) {
                    Ok(event) => Some(event),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                let (Some(player), Some(stage)) = (player.upgrade(), stage.upgrade()) else { return };
                stage.changed();
                let status = player.status();
                awake.set(status.state == State::Playing, keep_screen_on.load(Ordering::Relaxed));
                let counted = match &event {
                    Some(event) => session.on_event(&library, &stage, &status, event),
                    None => session.on_quiet(&library, &stage, &player, &autoplay, &status),
                };
                let edited = tags_edited.swap(false, Ordering::Relaxed);
                let phones = phones_changed.swap(false, Ordering::Relaxed);
                // Without it the music stops at the end of the queue, as it does without autoplay.
                let _ = autoplay.fill(&library, &player);
                if event.is_none() && !counted && !edited && !phones {
                    continue;
                }
                let mut update = update(&library, &stage, &mut other_songs, status, event);
                if let Some(error) = &update.error {
                    stage.report(error);
                }
                update.tracks_changed = counted || edited;
                media_keys.show(&update);
                let _ = updates.add(update);
            }
        })?;
        Ok(())
    }

    /// Replaces the queue with `ids` and plays the one at `start`. `source` is what the user started,
    /// such as the name of an album. With `mix` it is a single song, and autoplay goes on with songs like
    /// it. Returns whether the queue before that was one that the user has worked on, see
    /// [`DesktopPlayer::undo_play`].
    pub fn play(&self, ids: Vec<i64>, start: u32, source: String, mix: bool) -> Result<bool> {
        let tracks = self.library.tracks(&ids)?;
        // Tracks that no longer exist are left out, which moves the ones behind them.
        let first = ids.get(start as usize);
        let start = tracks.iter().position(|t| Some(&t.id) == first).unwrap_or(0);
        let edited = self.autoplay.is_edited();
        let status = self.player.status();
        let replaced = Replaced {
            queue: self.player.snapshot(),
            source: self.autoplay.info().source,
            position: status.position,
            playing: status.state == State::Playing,
        };
        let paths = tracks.into_iter().map(|t| t.path.into()).collect();
        self.autoplay.start(&self.player, Source { name: source, mix }, || {
            Ok(self.player.play_all(paths, start)?)
        })?;
        *self.replaced() = edited.then_some(replaced);
        Ok(edited)
    }

    /// Puts back the queue that the last [`DesktopPlayer::play`] has replaced, where it was.
    pub fn undo_play(&self) -> Result<()> {
        let Some(Replaced { queue, source, position, playing }) = self.replaced().take() else {
            return Ok(());
        };
        let paths = |items: Vec<Item>| items.into_iter().map(|item| item.path.to_path_buf()).collect();
        let current = queue.current.unwrap_or(0);
        self.autoplay.start(&self.player, source, || {
            let items = self.player.restore(paths(queue.items), queue.shuffle, current, position)?;
            self.player.add_autoplay(paths(queue.autoplay))?;
            Ok(items)
        })?;
        self.autoplay.edited();
        if playing {
            self.player.play();
        }
        Ok(())
    }

    fn replaced(&self) -> std::sync::MutexGuard<'_, Option<Replaced>> {
        self.replaced.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether to go on with songs from the library when the queue is through.
    #[frb(sync)]
    pub fn set_autoplay(&self, on: bool) {
        self.autoplay.set_on(on);
        if !on {
            self.player.clear_autoplay();
        }
    }

    /// Lets autoplay pick again. A new queue starts with all songs.
    pub fn set_mix_filter(&self, filter: MixFilter) -> Result<()> {
        let filter = match filter {
            MixFilter::All => CoreFilter::All,
            MixFilter::Favourites => CoreFilter::Favourites,
            MixFilter::RarelyPlayed => CoreFilter::RarelyPlayed,
            MixFilter::Similar => CoreFilter::Similar,
        };
        self.autoplay.set_filter(filter, &self.player);
        self.autoplay.fill(&self.library, &self.player)
    }

    /// What there is to say about the queue besides its items.
    #[frb(sync)]
    pub fn queue_info(&self) -> QueueInfo {
        let info = self.autoplay.info();
        QueueInfo {
            own: self.player.queue_and_own().1 as u32,
            source: info.source.name,
            mix: info.source.mix,
            filter: match self.autoplay.filter() {
                CoreFilter::All => MixFilter::All,
                CoreFilter::Favourites => MixFilter::Favourites,
                CoreFilter::RarelyPlayed => MixFilter::RarelyPlayed,
                CoreFilter::Similar => MixFilter::Similar,
            },
            topic: info.topic,
        }
    }

    /// Makes an item that autoplay has picked the last of the user's own.
    #[frb(sync)]
    pub fn keep_in_queue(&self, item: i64) {
        self.autoplay.edited();
        self.player.keep(item_id(item));
    }

    /// How loud a queue item is from beginning to end, in `bars` parts from 0 to 1. Missing if another
    /// one is asked for before it is done, or if the song is on a phone.
    pub fn waveform(&self, item: i64, bars: u32) -> Result<Option<Vec<f32>>> {
        let queue = self.player.queue();
        let Some(item) = queue.iter().find(|other| other.id == item_id(item)) else { return Ok(None) };
        let Waveforms { libmpv, temp, asked, one_at_a_time } = &self.waveforms;
        let this = asked.fetch_add(1, Ordering::Relaxed) + 1;
        let _turn = one_at_a_time.lock().unwrap_or_else(PoisonError::into_inner);
        let wanted = || asked.load(Ordering::Relaxed) == this;
        if !wanted() {
            return Ok(None);
        }
        Ok(music_player::waveform(libmpv.as_deref(), &item.path, temp, bars as usize, wanted)?)
    }

    /// The cover of a queue item in its full size, still encoded. Missing if the song has none, or is on
    /// a phone.
    pub fn picture(&self, item: i64) -> Option<Vec<u8>> {
        let queue = self.player.queue();
        let item = queue.iter().find(|other| other.id == item_id(item))?;
        music_core::picture_of(&item.path)
    }

    /// Replaces the queue with the songs in the folder of `file` and plays `file`. They do not have
    /// to be in the library.
    pub fn open_file(&self, file: String) -> Result<()> {
        open_file::play(&self.player, Path::new(&file))
    }

    /// Puts tracks right after the current one.
    pub fn play_next(&self, ids: Vec<i64>) -> Result<()> {
        self.autoplay.edited();
        self.player.insert_next(self.paths(&ids)?)?;
        Ok(())
    }

    /// Puts tracks at the end of the queue, in front of what autoplay has picked.
    pub fn enqueue(&self, ids: Vec<i64>) -> Result<()> {
        self.autoplay.edited();
        self.player.append(self.paths(&ids)?)?;
        Ok(())
    }

    fn paths(&self, ids: &[i64]) -> Result<Vec<PathBuf>> {
        Ok(self.library.tracks(ids)?.into_iter().map(|t| t.path.into()).collect())
    }

    pub fn clear_queue(&self) {
        self.player.clear();
    }

    /// The user's own tracks in the queue, in the order they play. Without those that are only on a phone.
    pub fn queue_tracks(&self) -> Result<Vec<i64>> {
        let (queue, own) = self.player.queue_and_own();
        let paths = queue[..own].iter().filter_map(|item| item.path.to_str());
        let mut ids = Vec::with_capacity(queue.len());
        for path in paths {
            ids.extend(self.library.track_at(path)?.map(|track| track.id));
        }
        Ok(ids)
    }

    /// Writes tags into the file of a track. The song is left as it was if this fails.
    ///
    /// Here and not in the library, because Windows may refuse to replace the song while it plays.
    pub fn edit_tags(&self, track: i64, changes: TagChanges) -> Result<()> {
        let edit = changes.into_core();
        let mut result = self.library.edit_tags(track, &edit);
        if let Err(music_core::Error::InUse) = result
            && let Some(track_row) = self.library.tracks(&[track])?.first()
        {
            let again = || self.library.edit_tags(track, &edit);
            // Still in use by someone else if the player does not have it.
            result = self.player.with_released(Path::new(&track_row.path), again).unwrap_or(result);
        }
        self.tags_edited.store(true, Ordering::Relaxed);
        Ok(result?)
    }

    /// Ids of the queue's items in the order they play. The same track can be in it twice.
    #[frb(sync)]
    pub fn queue(&self) -> Vec<i64> {
        self.player.queue().iter().map(|item| u64::from(item.id) as i64).collect()
    }

    /// The track of a queue item, if both still exist. Its id is 0 if it is only on a phone.
    #[frb(sync)]
    pub fn queue_row(&self, item: i64) -> Option<TrackRow> {
        let queue = self.player.queue();
        let item = queue.iter().find(|other| other.id == item_id(item))?;
        track_at(&self.library, &self.stage, &item.path)
    }

    /// The name of the file of a queue item, for those that are not in the library.
    #[frb(sync)]
    pub fn queue_file_name(&self, item: i64) -> Option<String> {
        let queue = self.player.queue();
        let item = queue.iter().find(|other| other.id == item_id(item))?;
        Some(file_name(item))
    }

    #[frb(sync)]
    pub fn jump_to(&self, item: i64) {
        self.player.jump_to(item_id(item));
    }

    /// Autoplay does not bring the song back.
    #[frb(sync)]
    pub fn remove_from_queue(&self, item: i64) {
        let (queue, own) = self.player.queue_and_own();
        if let Some(index) = queue.iter().position(|other| other.id == item_id(item)) {
            let path = queue[index].path.to_str();
            if let Ok(Some(track)) = path.map_or(Ok(None), |path| self.library.track_at(path)) {
                self.autoplay.reject(track.id);
            }
            if index < own {
                self.autoplay.edited();
            }
        }
        self.player.remove(item_id(item));
    }

    /// Moves an item so that it ends up at `index`.
    #[frb(sync)]
    pub fn move_in_queue(&self, item: i64, index: u32) {
        self.autoplay.edited();
        self.player.move_to(item_id(item), index as usize);
    }

    #[frb(sync)]
    pub fn position(&self) -> PlayerPosition {
        let status = self.player.status();
        PlayerPosition {
            position_ms: status.position.as_millis() as i64,
            duration_ms: status.duration.map(|d| d.as_millis() as i64),
        }
    }

    #[frb(sync)]
    pub fn toggle(&self) {
        self.player.toggle();
    }

    #[frb(sync)]
    pub fn next(&self) {
        self.player.next();
    }

    #[frb(sync)]
    pub fn previous(&self) {
        self.player.previous();
    }

    #[frb(sync)]
    pub fn seek(&self, position_ms: i64) {
        self.player.seek(Duration::from_millis(position_ms.max(0) as u64));
    }

    /// 0 to 100.
    #[frb(sync)]
    pub fn set_volume(&self, volume: f64) {
        self.player.set_volume(volume);
    }

    #[frb(sync)]
    pub fn set_muted(&self, muted: bool) {
        self.player.set_muted(muted);
    }

    #[frb(sync)]
    pub fn set_repeat(&self, repeat: PlayerRepeat) {
        self.player.set_repeat(match repeat {
            PlayerRepeat::Off => Repeat::Off,
            PlayerRepeat::All => Repeat::All,
            PlayerRepeat::One => Repeat::One,
        });
    }

    #[frb(sync)]
    pub fn set_levelling(&self, levelling: Levelling) {
        let mode = match levelling {
            Levelling::Off => GainMode::Off,
            Levelling::Track => GainMode::Track,
            Levelling::Album => GainMode::Album,
        };
        self.player.set_replay_gain(ReplayGain { mode, ..Default::default() });
    }

    /// Whether this is a laptop that goes to sleep on battery while music plays, unless its screen
    /// stays on.
    #[frb(sync, getter)]
    pub fn needs_screen(&self) -> bool {
        stay_awake::needs_screen()
    }

    /// Keeps the screen on while music plays on battery.
    #[frb(sync)]
    pub fn set_keep_screen_on(&self, keep: bool) {
        self.keep_screen_on.store(keep, Ordering::Relaxed);
    }

    #[frb(sync)]
    pub fn set_shuffle(&self, shuffle: bool) {
        self.player.set_shuffle(shuffle);
    }
}

fn item_id(id: i64) -> ItemId {
    ItemId::from(id as u64)
}

fn track_at(library: &Library, stage: &Stage, path: &Path) -> Option<TrackRow> {
    if let Some(song) = stage::guest(Some(stage), path) {
        let cover = song.art_key.map(|key| library.cover_path(&key)).filter(|path| path.exists());
        return Some(TrackRow {
            id: 0,
            title: song.title,
            artist: song.artist,
            album: song.album,
            folder: String::new(),
            duration_ms: song.duration_ms.try_into().unwrap_or(i32::MAX),
            cover: cover.map(|path| path.to_string_lossy().into_owned()),
            place: TrackPlace::Here,
            unavailable: false,
            rating: 0,
            play_count: 0,
        });
    }
    let track = library.track_at(path.to_str()?).ok()??;
    let stats = library.track_stats(&[track.id]).ok()?.pop()?;
    Some(row(library, track, stats))
}

fn update(
    library: &Library,
    stage: &Stage,
    other_songs: &mut OtherSongs,
    status: Status,
    event: Option<Event>,
) -> PlayerUpdate {
    let track = status.current.as_ref().and_then(|item| track_at(library, stage, &item.path));
    // Nor is a song of a phone a file here, if the phone has taken it back.
    let other =
        status.current.as_ref().filter(|item| track.is_none() && stage::guest_key(&item.path).is_none());
    PlayerUpdate {
        state: match status.state {
            State::Stopped => PlayState::Stopped,
            State::Playing => PlayState::Playing,
            State::Paused => PlayState::Paused,
        },
        queue_item: status.current.as_ref().map(|item| u64::from(item.id) as i64),
        queue_changed: matches!(event, Some(Event::QueueChanged)),
        tracks_changed: false,
        other_song: other.map(|item| other_songs.read(item)),
        phones: stage.connected(),
        track,
        volume: status.volume,
        muted: status.muted,
        repeat: match status.repeat {
            Repeat::Off => PlayerRepeat::Off,
            Repeat::All => PlayerRepeat::All,
            Repeat::One => PlayerRepeat::One,
        },
        shuffle: status.shuffle,
        error: match event {
            Some(Event::TrackFailed { item, reason }) => {
                let name = match track_at(library, stage, &item.path) {
                    Some(track) => track.title,
                    None => item.path.display().to_string(),
                };
                Some(format!("Could not play {name}: {reason}"))
            }
            Some(Event::OutputFailed { reason }) => {
                Some(format!("Could not open the sound device: {reason}"))
            }
            _ => None,
        },
    }
}
