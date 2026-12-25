//! Plays files that are opened from outside the app, such as with a double click in a file
//! manager. They do not have to be in the library, and do not get into it.
//!
//! On Windows the runner calls this before Flutter starts, so the music plays while the window is
//! still being built. [`DesktopPlayer::open`] then takes over the player.
//!
//! [`DesktopPlayer::open`]: crate::api::player::DesktopPlayer::open

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use anyhow::Result;
use music_player::{Config, Event, Item, ItemId, Player};
use music_sync::control::Stage;

use crate::api::player::OtherSong;
use crate::stage;

/// The one player of the program.
static PLAYER: Mutex<Slot> = Mutex::new(Slot { early: None, running: Weak::new() });

struct Slot {
    /// Started for a file, before the app was ready for it.
    early: Option<Started>,
    running: Weak<Player>,
}

pub struct Started {
    pub player: Arc<Player>,
    pub events: Receiver<Event>,
    /// For the songs of phones. The app makes the stage later, also when the player runs already.
    pub stage: Arc<OnceLock<Weak<Stage>>>,
}

pub fn start(config: Config) -> Result<Started> {
    let stage = Arc::new(OnceLock::new());
    let (player, events) = Player::new(Config {
        app_name: Some("Music".into()),
        streams: Some(stage::streams(stage.clone())),
        ..config
    })?;
    Ok(Started { player: Arc::new(player), events, stage })
}

fn slot() -> MutexGuard<'static, Slot> {
    PLAYER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Plays the songs in the folder of `file`, starting with `file`.
pub fn play(player: &Player, file: &Path) -> Result<()> {
    let (songs, index) = music_core::songs_in_folder_of(file);
    player.play_all(songs, index)?;
    Ok(())
}

/// Returns the player that already plays a file, or else what `start` makes, and whether it was
/// the former.
pub fn take_or_start(start: impl FnOnce() -> Result<Started>) -> Result<(Started, bool)> {
    let mut slot = slot();
    let early = slot.early.take();
    let is_early = early.is_some();
    let started = early.map_or_else(start, Ok)?;
    slot.running = Arc::downgrade(&started.player);
    Ok((started, is_early))
}

/// The name of the file without its extension.
pub fn file_name(item: &Item) -> String {
    item.path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// Reads the tags of songs that are not in the library, and remembers the last one.
#[derive(Default)]
pub struct OtherSongs(Option<(ItemId, OtherSong)>);

impl OtherSongs {
    pub fn read(&mut self, item: &Item) -> OtherSong {
        if let Some((id, song)) = &self.0
            && *id == item.id
        {
            return song.clone();
        }
        let song = match music_core::read_tags(&item.path) {
            Ok(tags) => OtherSong { title: tags.title, artist: tags.artist, album: tags.album },
            Err(_) => OtherSong { title: file_name(item), artist: String::new(), album: String::new() },
        };
        self.0 = Some((item.id, song.clone()));
        song
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::sync::mpsc::{Sender, channel};

    use music_player::{GainMode, ReplayGain};

    use super::*;

    /// Plays the file at `path`, and returns before it does. Called by
    /// `windows/runner/bridge.cpp`, also before anything else runs.
    ///
    /// # Safety
    /// `path` must be a string that ends with 0.
    #[unsafe(no_mangle)]
    unsafe extern "C" fn music_open_file(path: *const u16) {
        let path = unsafe {
            let length = (0..).take_while(|&i| *path.add(i) != 0).count();
            OsString::from_wide(std::slice::from_raw_parts(path, length))
        };
        // One thread for all files, so that the last one wins.
        static FILES: OnceLock<Sender<PathBuf>> = OnceLock::new();
        let files = FILES.get_or_init(|| {
            let (sender, files) = channel::<PathBuf>();
            std::thread::spawn(move || files.iter().for_each(|file| open(&file)));
            sender
        });
        let _ = files.send(path.into());
    }

    /// Failures are silent: without a player the app says so itself as soon as it is there, and
    /// files that do not play are reported by the player.
    fn open(file: &Path) {
        let mut slot = slot();
        if let Some(player) = slot.running.upgrade() {
            let _ = play(&player, file);
            return;
        }
        if slot.early.is_none() {
            let Ok(early) = start(Config::default()) else { return };
            apply_settings(&early.player);
            slot.early = Some(early);
        }
        if let Some(early) = &slot.early {
            let _ = play(&early.player, file);
        }
    }

    /// Everything that changes how loud a song is, from the settings file that the app writes. The
    /// rest can wait for the app.
    fn apply_settings(player: &Player) {
        let Some(settings) = settings() else { return };
        if let Some(volume) = settings["volume"].as_f64() {
            player.set_volume(volume);
        }
        let mode = match settings["levelling"].as_str() {
            Some("off") => GainMode::Off,
            Some("album") => GainMode::Album,
            _ => return,
        };
        player.set_replay_gain(ReplayGain { mode, ..ReplayGain::default() });
    }

    fn settings() -> Option<serde_json::Value> {
        let mut file = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        file.extend(["Music App", "settings.json"]);
        serde_json::from_slice(&std::fs::read(file).ok()?).ok()
    }
}
