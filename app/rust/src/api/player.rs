use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result};
use flutter_rust_bridge::frb;
use music_core::Library;
use music_player::{Config, Event, ItemId, Player, Repeat, State, Status};
use music_sync::control::Stage;

use super::library::{MusicLibrary, TrackPlace, TrackRow, row};
use super::tags::TagChanges;
use crate::frb_generated::StreamSink;
use crate::media_keys::MediaKeys;
use crate::session::{self, Session};
use crate::stage::{self, Controlled};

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

pub struct PlayerUpdate {
    pub state: PlayState,
    /// The selected track, also while stopped. Its id is 0 if it is only on a phone.
    pub track: Option<TrackRow>,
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
    /// Where phones find this player.
    pub(crate) stage: Arc<Stage>,
    phones_changed: Arc<AtomicBool>,
}

impl Drop for DesktopPlayer {
    fn drop(&mut self) {
        // The server that shares the stage may live on, and must not keep the music playing.
        self.stage.set_player(None);
    }
}

impl DesktopPlayer {
    /// Starts with the queue of the last session, stopped where it was.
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
        let stage_slot = Arc::new(OnceLock::new());
        let (player, events) = Player::new(Config {
            library: libmpv.map(PathBuf::from),
            app_name: Some("Music".into()),
            mpv_options: if silent { vec![("ao".into(), "null".into())] } else { vec![] },
            streams: Some(stage::streams(stage_slot.clone())),
        })?;
        // An unreadable queue must not keep the app from starting.
        let _ = session::restore(&library.library, &player);
        let (player, library) = (Arc::new(player), library.library.clone());
        let phones_changed = Arc::new(AtomicBool::new(false));
        let changed = phones_changed.clone();
        let songs = Path::new(&data_dir).join("from-phones");
        let stage =
            Stage::new(library.clone(), &name, &songs, move || changed.store(true, Ordering::Relaxed))?;
        let _ = stage_slot.set(Arc::downgrade(&stage));
        stage.set_player(Some(Arc::new(Controlled {
            player: player.clone(),
            library: library.clone(),
            stage: Arc::downgrade(&stage),
        })));
        Ok(Self {
            player,
            library,
            events: Mutex::new(Some(events)),
            tags_edited: Arc::default(),
            stage,
            phones_changed,
        })
    }

    /// Sends the state now and after every change. Can be called once.
    pub fn updates(&self, updates: StreamSink<PlayerUpdate>) -> Result<()> {
        let events = self.events.lock().unwrap_or_else(PoisonError::into_inner).take();
        let events = events.context("the player's updates are already being followed")?;
        // The app has just set the volume and so on. Without waiting for that, it would hear the
        // old values.
        self.player.snapshot();
        let _ = updates.add(update(&self.library, &self.stage, self.player.status(), None));
        let library = self.library.clone();
        let tags_edited = self.tags_edited.clone();
        let (stage, phones_changed) = (Arc::downgrade(&self.stage), self.phones_changed.clone());
        // Weak, because the loop below ends when the player is dropped.
        let player = Arc::downgrade(&self.player);
        // Not on the bridge's own threads: there are only a few, and this one never finishes.
        std::thread::Builder::new().name("player-events".into()).spawn(move || {
            let mut media_keys = MediaKeys::new(player.clone());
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
                let counted = match &event {
                    Some(event) => session.on_event(&library, &stage, &status, event),
                    None => session.on_quiet(&library, &stage, &player, &status),
                };
                let edited = tags_edited.swap(false, Ordering::Relaxed);
                let phones = phones_changed.swap(false, Ordering::Relaxed);
                if event.is_none() && !counted && !edited && !phones {
                    continue;
                }
                let mut update = update(&library, &stage, status, event);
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

    /// Replaces the queue with `ids` and plays the one at `start`.
    pub fn play(&self, ids: Vec<i64>, start: u32) -> Result<()> {
        let tracks = self.library.tracks(&ids)?;
        // Tracks that no longer exist are left out, which moves the ones behind them.
        let first = ids.get(start as usize);
        let start = tracks.iter().position(|t| Some(&t.id) == first).unwrap_or(0);
        self.player.play_all(tracks.into_iter().map(|t| t.path.into()).collect(), start)?;
        Ok(())
    }

    /// Puts tracks right after the current one.
    pub fn play_next(&self, ids: Vec<i64>) -> Result<()> {
        self.player.insert_next(self.paths(&ids)?)?;
        Ok(())
    }

    /// Puts tracks at the end of the queue.
    pub fn enqueue(&self, ids: Vec<i64>) -> Result<()> {
        self.player.append(self.paths(&ids)?)?;
        Ok(())
    }

    fn paths(&self, ids: &[i64]) -> Result<Vec<PathBuf>> {
        Ok(self.library.tracks(ids)?.into_iter().map(|t| t.path.into()).collect())
    }

    pub fn clear_queue(&self) {
        self.player.clear();
    }

    /// The tracks in the queue, in the order they play. Without those that are only on a phone.
    pub fn queue_tracks(&self) -> Result<Vec<i64>> {
        let queue = self.player.queue();
        let paths = queue.iter().filter_map(|item| item.path.to_str());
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

    #[frb(sync)]
    pub fn jump_to(&self, item: i64) {
        self.player.jump_to(item_id(item));
    }

    #[frb(sync)]
    pub fn remove_from_queue(&self, item: i64) {
        self.player.remove(item_id(item));
    }

    /// Moves an item so that it ends up at `index`.
    #[frb(sync)]
    pub fn move_in_queue(&self, item: i64, index: u32) {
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
            duration_ms: song.duration_ms.try_into().unwrap_or(i32::MAX),
            cover: cover.map(|path| path.to_string_lossy().into_owned()),
            place: TrackPlace::Here,
            rating: 0,
            play_count: 0,
        });
    }
    let track = library.track_at(path.to_str()?).ok()??;
    let stats = library.track_stats(&[track.id]).ok()?.pop()?;
    Some(row(library, track, stats))
}

fn update(library: &Library, stage: &Stage, status: Status, event: Option<Event>) -> PlayerUpdate {
    PlayerUpdate {
        state: match status.state {
            State::Stopped => PlayState::Stopped,
            State::Playing => PlayState::Playing,
            State::Paused => PlayState::Paused,
        },
        queue_item: status.current.as_ref().map(|item| u64::from(item.id) as i64),
        queue_changed: matches!(event, Some(Event::QueueChanged)),
        tracks_changed: false,
        phones: stage.connected(),
        track: status.current.and_then(|item| track_at(library, stage, &item.path)),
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
