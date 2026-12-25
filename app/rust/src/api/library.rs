use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use anyhow::Result;
use flutter_rust_bridge::frb;
use music_core::{
    Availability, FolderWatcher, Library, MixFilter, ScanProgress, ScanReport, Track, TrackStats, WatchTiming,
};

use crate::frb_generated::StreamSink;

#[frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
    // The line above lets everything through, and on Android the jni crate logs every single call.
    log::set_max_level(log::LevelFilter::Info);
}

pub enum TrackOrder {
    Title,
    Artist,
    Album,
    RecentlyAdded,
}

/// Where the sound of a track is.
pub enum TrackPlace {
    /// An ordinary file on this device. The paired computer does not have the song.
    Here,
    /// The same, waiting to be copied to the paired computer.
    Copying,
    /// An ordinary file on this device, and the paired computer has the song too.
    Both,
    /// Only on the paired computer.
    Computer,
    /// Only on the paired computer, and waiting to be downloaded.
    Waiting,
    Downloaded,
}

pub struct TrackRow {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The name of the folder that the file is in.
    pub folder: String,
    pub duration_ms: i32,
    pub cover: Option<String>,
    pub place: TrackPlace,
    /// Its disk is unplugged.
    pub unavailable: bool,
    /// 1 to 5 stars, or 0 when not rated.
    pub rating: u8,
    pub play_count: u32,
}

pub struct Album {
    pub title: String,
    /// Missing for a compilation of several artists.
    pub artist: Option<String>,
    pub year: Option<i32>,
    pub cover: Option<String>,
    /// In the order of the album.
    pub track_ids: Vec<i64>,
}

pub struct Artist {
    pub name: String,
    pub album_count: u32,
    pub cover: Option<String>,
    /// By album, then in the order of the album.
    pub track_ids: Vec<i64>,
}

/// What the platform player needs, as one list per field: that is much cheaper to send over a
/// platform channel than thousands of small objects.
pub struct QueueItems {
    pub ids: Vec<i64>,
    pub paths: Vec<String>,
    pub titles: Vec<String>,
    pub artists: Vec<String>,
    /// Empty when the track has no cover.
    pub covers: Vec<String>,
    /// How much louder to play each track, in dB, to make tracks equally loud. NaN when its file
    /// does not say.
    pub track_gains: Vec<f64>,
    /// The same for the whole album.
    pub album_gains: Vec<f64>,
}

pub struct ScanUpdate {
    /// The folder that is being searched. Missing once all songs are found and are being read.
    pub folder: Option<String>,
    /// Songs found so far, new or not.
    pub found: u32,
    pub done: u32,
    pub total: u32,
    /// Set on the last update.
    pub summary: Option<ScanSummary>,
}

pub struct ScanSummary {
    pub added: u32,
    pub updated: u32,
    pub unchanged: u32,
    pub missing: u32,
    /// Files that could not be read, each with the reason.
    pub failed: Vec<String>,
    /// Folders that could not be reached, such as an unplugged drive.
    pub unavailable: Vec<String>,
    /// Folders that are there but could not be read, each with the reason.
    pub unreadable: Vec<String>,
    pub cancelled: bool,
}

#[frb(opaque)]
pub struct MusicLibrary {
    pub(crate) library: Arc<Library>,
    cancel: AtomicBool,
    watcher: Mutex<Option<FolderWatcher>>,
}

impl MusicLibrary {
    pub fn open(dir: String) -> Result<MusicLibrary> {
        Ok(Self {
            library: shared_library(PathBuf::from(dir))?,
            cancel: AtomicBool::new(false),
            watcher: Mutex::new(None),
        })
    }

    pub fn track_ids(&self, order: TrackOrder) -> Result<Vec<i64>> {
        Ok(self.library.track_ids(match order {
            TrackOrder::Title => music_core::SortOrder::Title,
            TrackOrder::Artist => music_core::SortOrder::Artist,
            TrackOrder::Album => music_core::SortOrder::Album,
            TrackOrder::RecentlyAdded => music_core::SortOrder::RecentlyAdded,
        })?)
    }

    pub fn search(&self, text: String) -> Result<Vec<i64>> {
        Ok(self.library.search(&text)?)
    }

    /// The song and up to `count` that go well with it, all of them on this device. Empty if the song is
    /// not.
    pub fn mix(&self, track: i64, count: u32) -> Result<Vec<i64>> {
        let songs = self.library.mix(&[track], &[track].into(), MixFilter::All, count as usize)?;
        Ok(if songs.is_empty() { songs } else { [vec![track], songs].concat() })
    }

    /// Those of `ids` that this device can play without the paired computer.
    pub fn playable_offline(&self, ids: Vec<i64>) -> Result<Vec<i64>> {
        let elsewhere: HashSet<i64> = self.library.tracks_not_downloaded()?.into_iter().collect();
        Ok(ids.into_iter().filter(|id| !elsewhere.contains(id)).collect())
    }

    /// All albums by title.
    pub fn albums(&self) -> Result<Vec<Album>> {
        Ok(self.library.albums()?.into_iter().map(|a| album(&self.library, a)).collect())
    }

    /// All artists by name.
    pub fn artists(&self) -> Result<Vec<Artist>> {
        Ok(self.library.artists()?.into_iter().map(|a| artist(&self.library, a)).collect())
    }

    /// Rows for the visible part of a list. Synchronous, so a list never shows blank rows. Keep
    /// `ids` to about a screenful.
    #[frb(sync)]
    pub fn rows(&self, ids: Vec<i64>) -> Result<Vec<TrackRow>> {
        let tracks = self.library.tracks(&ids)?;
        let ids: Vec<i64> = tracks.iter().map(|t| t.id).collect();
        let stats = self.library.track_stats(&ids)?;
        Ok(tracks.into_iter().zip(stats).map(|(t, s)| row(&self.library, t, s)).collect())
    }

    pub fn queue_items(&self, ids: Vec<i64>) -> Result<QueueItems> {
        let mut items = QueueItems {
            ids: vec![],
            paths: vec![],
            titles: vec![],
            artists: vec![],
            covers: vec![],
            track_gains: vec![],
            album_gains: vec![],
        };
        for t in self.library.tracks(&ids)? {
            items.ids.push(t.id);
            items.paths.push(super::sync::playback_source(&self.library, &t).unwrap_or(t.path));
            items.titles.push(t.title);
            items.artists.push(t.artist);
            items.covers.push(cover(&self.library, t.art_key).unwrap_or_default());
        }
        for (track, album) in self.library.gains(&items.ids)? {
            items.track_gains.push(track.unwrap_or(f64::NAN));
            items.album_gains.push(album.unwrap_or(f64::NAN));
        }
        Ok(items)
    }

    /// Makes the library match `paths` exactly.
    pub fn scan_files(&self, paths: Vec<String>, updates: StreamSink<ScanUpdate>) -> Result<()> {
        self.cancel.store(false, Ordering::Relaxed);
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let report = self.library.scan_files(&paths, &self.cancel, &|p| send(&updates, p))?;
        send_summary(&updates, report);
        Ok(())
    }

    pub fn folders(&self) -> Result<Vec<String>> {
        Ok(self.library.folders()?)
    }

    /// Call [`MusicLibrary::scan`] afterwards to read the folder.
    pub fn add_folder(&self, path: String) -> Result<()> {
        Ok(self.library.add_folder(Path::new(&path))?)
    }

    /// Call [`MusicLibrary::scan`] afterwards to hide the folder's tracks.
    pub fn remove_folder(&self, path: String) -> Result<()> {
        Ok(self.library.remove_folder(&path)?)
    }

    /// Brings the library up to date with all folders.
    pub fn scan(&self, updates: StreamSink<ScanUpdate>) -> Result<()> {
        self.cancel.store(false, Ordering::Relaxed);
        let report = self.library.scan(&self.cancel, &|p| send(&updates, p))?;
        send_summary(&updates, report);
        Ok(())
    }

    /// Follows changes in the folders until the library is dropped. Sends a summary after every
    /// scan that a change caused.
    pub fn watch(&self, updates: StreamSink<ScanUpdate>) -> Result<()> {
        let watcher = self.library.watch(WatchTiming::default(), move |result| match result {
            Ok(report) => send_summary(&updates, report),
            Err(e) => {
                let _ = updates.add_error(anyhow::Error::from(e));
            }
        })?;
        *self.watcher.lock().unwrap_or_else(PoisonError::into_inner) = Some(watcher);
        Ok(())
    }

    /// Fills this library with synthetic tracks, to test scrolling.
    pub fn fill_with_test_tracks(
        &self,
        dir: String,
        count: u32,
        updates: StreamSink<ScanUpdate>,
    ) -> Result<()> {
        music_core::stress::fill(&self.library, Path::new(&dir), count as usize, &|p| send(&updates, p))?;
        Ok(())
    }

    /// Keeps what was read so far. Changes in the folders do not start another scan until the next
    /// call of [`MusicLibrary::scan`].
    #[frb(sync)]
    pub fn cancel_scan(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.library.stop_scan();
    }

    /// The file that says what the last scans did.
    #[frb(sync)]
    pub fn scan_log(&self) -> String {
        self.library.scan_log().to_string_lossy().into_owned()
    }
}

/// The library in `dir`. On a phone, the music service can outlive the UI, which then opens the
/// library again. Both must use the same one.
fn shared_library(dir: PathBuf) -> Result<Arc<Library>> {
    static OPEN: Mutex<Vec<(PathBuf, Weak<Library>)>> = Mutex::new(Vec::new());
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    open.retain(|(_, library)| library.strong_count() > 0);
    if let Some(library) = open.iter().find(|(d, _)| *d == dir).and_then(|(_, library)| library.upgrade()) {
        return Ok(library);
    }
    let library = Arc::new(Library::open(&dir)?);
    open.push((dir, Arc::downgrade(&library)));
    Ok(library)
}

pub(crate) fn row(library: &Library, track: Track, stats: TrackStats) -> TrackRow {
    let place = match library.availability(track.id) {
        Ok(Availability::Desktop) => TrackPlace::Computer,
        Ok(Availability::Waiting) => TrackPlace::Waiting,
        Ok(Availability::Downloaded) => TrackPlace::Downloaded,
        Ok(Availability::Uploading) => TrackPlace::Copying,
        Ok(Availability::Both) => TrackPlace::Both,
        Ok(Availability::Own) | Err(_) => TrackPlace::Here,
    };
    // Covers from the computer arrive after the songs do.
    let cover = cover(library, track.art_key)
        .filter(|path| matches!(place, TrackPlace::Here | TrackPlace::Copying) || Path::new(path).exists());
    // A download is in a folder of the app, which means nothing to the user.
    let folder = match place {
        TrackPlace::Computer | TrackPlace::Waiting | TrackPlace::Downloaded => {
            library.folder_on_desktop(track.id).ok().flatten()
        }
        _ => Path::new(&track.path).parent().and_then(Path::file_name).map(|f| f.to_string_lossy().into()),
    };
    TrackRow {
        id: track.id,
        title: track.title,
        artist: track.artist,
        album: track.album,
        folder: folder.unwrap_or_default(),
        duration_ms: track.duration_ms.try_into().unwrap_or(i32::MAX),
        cover,
        place,
        unavailable: library.is_unavailable(&track.path),
        rating: stats.rating.unwrap_or(0),
        play_count: stats.play_count.try_into().unwrap_or(0),
    }
}

pub(crate) fn album(library: &Library, album: music_core::Album) -> Album {
    Album {
        title: album.title,
        artist: album.artist,
        year: album.year.and_then(|year| year.try_into().ok()),
        cover: cover(library, album.art_key),
        track_ids: album.track_ids,
    }
}

pub(crate) fn artist(library: &Library, artist: music_core::Artist) -> Artist {
    Artist {
        name: artist.name,
        album_count: artist.album_count as u32,
        cover: cover(library, artist.art_key),
        track_ids: artist.track_ids,
    }
}

fn cover(library: &Library, key: Option<String>) -> Option<String> {
    key.map(|key| library.cover_path(&key).to_string_lossy().into_owned())
}

fn send(updates: &StreamSink<ScanUpdate>, p: ScanProgress) {
    // Fails only when the UI stopped listening, which must not stop the scan.
    let _ = updates.add(ScanUpdate {
        folder: p.folder,
        found: p.found as u32,
        done: p.done as u32,
        total: p.total as u32,
        summary: None,
    });
}

fn send_summary(updates: &StreamSink<ScanUpdate>, report: ScanReport) {
    let summary = ScanSummary {
        added: report.added as u32,
        updated: report.updated as u32,
        unchanged: report.unchanged as u32,
        missing: report.missing as u32,
        failed: with_reasons(report.failed),
        unavailable: report.unavailable,
        unreadable: with_reasons(report.unreadable),
        cancelled: report.cancelled,
    };
    let _ = updates.add(ScanUpdate { folder: None, found: 0, done: 0, total: 0, summary: Some(summary) });
}

fn with_reasons(paths: Vec<(String, String)>) -> Vec<String> {
    paths.into_iter().map(|(path, reason)| format!("{path}: {reason}")).collect()
}
