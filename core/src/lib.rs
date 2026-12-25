//! Music library: scanning, tags, covers, search, playlists, ratings and play counts.
//!
//! Knows nothing about the UI. All methods take `&self` and are safe to call from any thread.
//! Reads use their own database connection, so they never wait for a running scan.

mod art;
mod audio;
mod browse;
mod catalog;
mod db;
mod discover;
mod disks;
mod edit;
mod error;
mod folder;
mod folders;
mod in_place;
mod index;
mod info;
mod lyrics;
mod m3u;
mod merge;
mod mix;
mod model;
mod native;
mod own_files;
mod patience;
mod playlist;
mod query;
mod queue;
mod remote;
mod scan_log;
mod smart;
mod sound;
mod stats;
#[cfg(feature = "stress")]
pub mod stress;
mod tags;
mod text;
mod uploads;
#[cfg(feature = "watch")]
mod watch;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

pub use browse::{Album, Artist};
pub use catalog::{CatalogChanges, CatalogTrack, file_version, version_on_disk};
pub use db::LIBRARY_VERSION;
pub use discover::{Found, Place, Recent, SongFolder, SongsInFolder};
pub use disks::{Disk, Disks, SystemDisks};
pub use edit::{CommonTags, SongTags, TagEdit};
pub use error::{Error, Result};
pub use folder::songs_in_folder_of;
pub use index::{ScanProgress, ScanReport};
pub use info::{FoundInfo, InfoFill, Lookup, MissingInfo, Wanted};
pub use lyrics::{LyricLine, Lyrics, LyricsSource};
pub use m3u::PlaylistImport;
pub use merge::{ItemState, PlayState, PlaylistState, RatingState, SyncSide, UserChanges};
pub use mix::MixFilter;
pub use model::{SortOrder, Track};
pub use own_files::OwnFileCandidate;
pub use playlist::{Playlist, PlaylistItem};
pub use queue::{Queue, Repeat};
pub use remote::{Availability, OfflineSummary, PlayableTrack, RemoteTrack};
pub use smart::{
    DateField, DateOp, Match, NumberField, NumberOp, Rule, RuleGroup, SmartRules, SmartSort, TextField,
    TextOp,
};
pub use sound::Sound;
pub use stats::{PlayCounter, TrackStats, counts_as_play};
pub use tags::{Tags, is_audio, picture_of, read as read_tags};
pub use uploads::{Upload, sound_of_song};
#[cfg(feature = "watch")]
pub use watch::{FolderWatcher, WatchTiming};

/// An open music library.
pub struct Library {
    writer: Mutex<Connection>,
    reader: Mutex<Connection>,
    /// Held for a whole scan, so two scans never run at once.
    scanning: Mutex<()>,
    /// See [`Library::stop_scan`].
    stopped: AtomicBool,
    broken_files: Mutex<index::BrokenFiles>,
    /// Folders that could not be reached when the library last looked.
    unavailable: Mutex<Vec<String>>,
    disks: Arc<dyn Disks>,
    unanswered: patience::Unanswered,
    log: scan_log::ScanLog,
    art: Arc<art::ArtStore>,
    /// Backups of songs that are being edited in place.
    edits: PathBuf,
    /// Covers that were found online and wait for the user.
    found_covers: PathBuf,
}

impl Library {
    /// Opens the library stored in `dir`, creating it if needed.
    pub fn open(dir: &Path) -> Result<Self> {
        Self::open_with_disks(dir, Arc::new(SystemDisks))
    }

    /// For tests that plug disks in and out.
    pub fn open_with_disks(dir: &Path, disks: Arc<dyn Disks>) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let file = dir.join("library.db");
        let writer = db::open_writer(&file)?;
        let reader = db::open_reader(&file)?;
        let library = Self {
            writer: Mutex::new(writer),
            reader: Mutex::new(reader),
            scanning: Mutex::new(()),
            stopped: AtomicBool::new(false),
            broken_files: Mutex::default(),
            unavailable: Mutex::default(),
            disks,
            unanswered: patience::Unanswered::default(),
            log: scan_log::ScanLog::new(dir.join("scan.log")),
            art: Arc::new(art::ArtStore::new(dir.join("covers"))),
            edits: dir.join("edits"),
            found_covers: dir.join("found"),
        };
        // The first scan does this too, but the queue of the last session is loaded before it.
        let folders = library.find_folders(Duration::from_secs(2))?;
        library.set_unavailable(folders.into_iter().filter(|f| !f.connected).map(|f| f.path).collect());
        Ok(library)
    }

    /// The file that says what the last scans did.
    pub fn scan_log(&self) -> &Path {
        self.log.path()
    }

    /// Path of the square cover thumbnail for a [`Track::art_key`].
    pub fn cover_path(&self, art_key: &str) -> PathBuf {
        self.art.path(art_key)
    }

    // A panic while holding a lock cannot leave SQLite inconsistent: an open transaction rolls
    // back when it is dropped. So a poisoned lock is safe to reuse.
    pub(crate) fn writer(&self) -> MutexGuard<'_, Connection> {
        self.writer.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn reader(&self) -> MutexGuard<'_, Connection> {
        self.reader.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
