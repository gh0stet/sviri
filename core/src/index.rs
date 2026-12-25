use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, named_params, params};
use walkdir::WalkDir;

use crate::art::ArtStore;
use crate::folders::{is_under, is_under_any};
use crate::patience::{Outcome, wait_for, work_through};
use crate::tags::{self, Tags};
use crate::text::sort_key;
use crate::{Error, Library, Result};

/// Files read and committed together. Starts small and grows as long as a batch takes less than
/// [`BATCH_TIME`], so that songs also show up soon when they come from a slow USB stick.
const FIRST_BATCH: usize = 16;
const LARGEST_BATCH: usize = 256;
const BATCH_TIME: Duration = Duration::from_secs(1);

/// More progress reports than this are of no use to anyone.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// A file or folder that takes longer than this is skipped. Long enough for a hard disk to wake up.
const PATIENCE: Duration = Duration::from_secs(30);

/// After this many files that took too long, the rest of the folder is not even tried.
const MAX_SLOW_FILES: usize = 3;

/// Reading more files at once only makes a USB stick slower.
const READERS: usize = 8;

/// What the log mentions although it worked, and how often it says where a scan is.
const SLOW_FILE: Duration = Duration::from_secs(5);
const LOG_EVERY: Duration = Duration::from_secs(10);

/// What systems keep at the top of a drive. Deleted songs in there must not come back.
const SYSTEM_FOLDERS: &[&str] = &[
    "$RECYCLE.BIN",
    "RECYCLER",
    "RECYCLED",
    "System Volume Information",
    ".Trashes",
    ".Spotlight-V100",
    ".fseventsd",
    "lost+found",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanProgress {
    /// The folder that is being searched. `None` once all songs are found and are being read.
    pub folder: Option<String>,
    /// Songs found so far, new or not.
    pub found: usize,
    /// New or changed files handled so far.
    pub done: usize,
    /// New or changed files in total. Unchanged files are not counted.
    pub total: usize,
}

type OnProgress<'a> = &'a (dyn Fn(ScanProgress) + Sync);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    pub added: usize,
    pub updated: usize,
    /// Files found at a new path that kept their old identity.
    pub moved: usize,
    pub missing: usize,
    pub unchanged: usize,
    /// Files that could not be read, with the reason.
    pub failed: Vec<(String, String)>,
    /// Folders that could not be reached, such as an unplugged drive. Their tracks are kept.
    pub unavailable: Vec<String>,
    /// Folders that are there but could not be read, with the reason. Their tracks are kept.
    pub unreadable: Vec<(String, String)>,
    pub cancelled: bool,
}

/// Files that are no songs, whatever their name says, with their time, size and the reason. Remembered
/// so that not every scan reads them again.
pub(crate) type BrokenFiles = HashMap<String, (i64, i64, String)>;

#[derive(Clone)]
struct FileInfo {
    path: String,
    mtime_ms: i64,
    size: i64,
}

struct Known {
    id: i64,
    mtime_ms: i64,
    size: i64,
    missing: bool,
}

/// Cover key per folder, so a folder of loose tracks is listed once and not once per track.
type FolderArt = Mutex<HashMap<PathBuf, Option<String>>>;

pub(crate) enum Stored {
    Added,
    Updated,
    Moved,
}

impl Library {
    /// Brings the library up to date with all folders.
    pub fn scan(&self, cancel: &AtomicBool, progress: OnProgress) -> Result<ScanReport> {
        self.stopped.store(false, Ordering::Relaxed);
        self.broken_files.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.rescan(cancel, progress)
    }

    /// Ends a running scan and keeps what it has read so far. Until the next call of
    /// [`Library::scan`], changes in the folders do not start another one.
    pub fn stop_scan(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    pub(crate) fn scan_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// A scan that the user did not ask for.
    pub(crate) fn rescan(&self, cancel: &AtomicBool, progress: OnProgress) -> Result<ScanReport> {
        let cancelled = || cancel.load(Ordering::Relaxed) || self.scan_stopped();
        let _guard = self.scanning.lock().unwrap_or_else(|e| e.into_inner());
        let started = Instant::now();
        let mut report = ScanReport::default();
        let mut files = Vec::new();
        let mut roots = Vec::new();
        for folder in self.find_folders(PATIENCE)? {
            let disk = folder.disk.as_ref().map_or_else(String::new, |disk| format!(" on {disk:?}"));
            self.log.add(&format!("scan {}{disk}, connected: {}", folder.path, folder.connected));
            if !folder.connected {
                report.unavailable.push(folder.path);
                continue;
            }
            let Some(mut walk) = self.walk(&folder.path, files.len(), &cancelled, progress) else {
                report.cancelled = true;
                break;
            };
            let given_up = walk.unreadable.iter().any(|(path, _)| *path == folder.path);
            if !given_up && !self.is_connected(&folder.path, PATIENCE) {
                // Unplugged just now. What is missing from the list is not deleted.
                self.log.add(&format!("{} was unplugged", folder.path));
                report.unavailable.push(folder.path);
                continue;
            }
            files.append(&mut walk.files);
            report.failed.append(&mut walk.failed);
            report.unreadable.append(&mut walk.unreadable);
            roots.push(folder.path);
        }
        self.set_unavailable(report.unavailable.clone());
        if !report.cancelled {
            report = self.index(files, &roots, report, &cancelled, progress)?;
        }
        self.log.add(&format!(
            "scan done after {:?}: {} added, {} updated, {} moved, {} missing, {} unchanged, {} failed, \
             unavailable: {:?}, unreadable: {:?}, cancelled: {}",
            started.elapsed(),
            report.added,
            report.updated,
            report.moved,
            report.missing,
            report.unchanged,
            report.failed.len(),
            report.unavailable,
            report.unreadable,
            report.cancelled,
        ));
        Ok(report)
    }

    /// Lists the songs in a folder. `None` when cancelled.
    fn walk(
        &self,
        folder: &str,
        found_before: usize,
        cancelled: &dyn Fn() -> bool,
        progress: OnProgress,
    ) -> Option<Walk> {
        let position = Arc::new(WalkPosition::default());
        let (root, shared) = (folder.to_owned(), position.clone());
        let answer = self.unanswered.ask(folder, PATIENCE, move || walk(&root, &shared));
        let mut log_at = Instant::now() + LOG_EVERY;
        let mut last = (0, Instant::now());
        let mut stopped = false;
        let mut alive = || {
            let steps = position.steps.load(Ordering::Relaxed);
            let found = position.found.load(Ordering::Relaxed);
            let at = position.folder.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if steps != last.0 {
                last = (steps, Instant::now());
            }
            if Instant::now() > log_at {
                log_at = Instant::now() + LOG_EVERY;
                self.log.add(&format!("still searching, {steps} files and folders, {found} songs, at {at}"));
            }
            progress(ScanProgress { folder: Some(at), found: found_before + found, done: 0, total: 0 });
            stopped = cancelled();
            !stopped && last.1.elapsed() < PATIENCE
        };
        // Also for a folder that is searched in no time.
        let walk = match alive() {
            true => answer.and_then(|answer| wait_for(&answer, &mut alive)),
            false => None,
        };
        position.stop.store(true, Ordering::Relaxed);
        if stopped {
            return None;
        }
        Some(walk.unwrap_or_else(|| {
            let at = position.folder.lock().unwrap_or_else(|e| e.into_inner()).clone();
            self.log.add(&format!("gave up on {folder}, no answer at {at}"));
            let reason = "the drive does not respond".to_owned();
            Walk { unreadable: vec![(folder.to_owned(), reason)], ..Walk::default() }
        }))
    }

    /// Brings the library up to date with an explicit list of files. For Android, where the
    /// system media index lists files faster than walking the storage does.
    ///
    /// The list is the whole library: tracks that are not in it become missing.
    pub fn scan_files(
        &self,
        paths: &[PathBuf],
        cancel: &AtomicBool,
        progress: OnProgress,
    ) -> Result<ScanReport> {
        let _guard = self.scanning.lock().unwrap_or_else(|e| e.into_inner());
        let mut report = ScanReport::default();
        let mut files = Vec::with_capacity(paths.len());
        for path in paths.iter().filter(|p| tags::is_audio(p)) {
            match std::fs::metadata(path).map_err(Error::from).and_then(|meta| file_info(path, &meta)) {
                Ok(file) => files.push(file),
                Err(e) => report.failed.push((path.to_string_lossy().into_owned(), e.to_string())),
            }
        }
        self.index(files, &[], report, &|| cancel.load(Ordering::Relaxed), progress)
    }

    fn index(
        &self,
        mut files: Vec<FileInfo>,
        roots: &[String],
        mut report: ScanReport,
        cancelled: &dyn Fn() -> bool,
        progress: OnProgress,
    ) -> Result<ScanReport> {
        // Overlapping folders list the same file twice.
        files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        files.dedup_by(|a, b| a.path == b.path);
        let found = files.len();

        let mut known = self.known_files()?;
        let known_broken = self.broken_files.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut broken = BrokenFiles::new();
        let mut returned = Vec::new();
        let mut changed = Vec::new();
        for file in files {
            match known.remove(&file.path) {
                Some(k) if k.mtime_ms == file.mtime_ms && k.size == file.size => {
                    report.unchanged += 1;
                    if k.missing {
                        returned.push(k.id);
                    }
                }
                _ => match known_broken.get(&file.path) {
                    Some((mtime_ms, size, reason)) if (*mtime_ms, *size) == (file.mtime_ms, file.size) => {
                        report.failed.push((file.path.clone(), reason.clone()));
                        broken.insert(file.path, (file.mtime_ms, file.size, reason.clone()));
                    }
                    _ => changed.push(file),
                },
            }
        }

        // What is left in `known` was not found on disk. This runs before new files are added,
        // so that a moved file can take over the row it left behind.
        let unread: Vec<String> = report
            .unavailable
            .iter()
            .chain(report.unreadable.iter().map(|(path, _)| path))
            .cloned()
            .collect();
        let gone: Vec<i64> = known
            .iter()
            .filter(|(path, k)| !k.missing && !is_under_any(path, &unread))
            .map(|(_, k)| k.id)
            .collect();
        report.missing = gone.len();
        self.set_missing(&gone, true)?;
        self.set_missing(&returned, false)?;

        let folder_art = Arc::new(FolderArt::default());
        let total = changed.len();
        let mut done = 0;
        let mut slow_files = 0;
        let mut log_at = Instant::now() + LOG_EVERY;
        let mut throttle = Instant::now();
        progress(ScanProgress { folder: None, found, done, total });
        let mut batch_size = FIRST_BATCH;
        while !changed.is_empty() {
            let started = Instant::now();
            let rest = changed.split_off(batch_size.min(changed.len()));
            let batch = std::mem::replace(&mut changed, rest);
            let (art, folder_art) = (self.art.clone(), folder_art.clone());
            let read = move |file: &FileInfo| read_file(file, &art, &folder_art);
            let outcomes = work_through(batch.clone(), READERS, PATIENCE, read, &mut |in_batch| {
                if throttle.elapsed() >= PROGRESS_EVERY {
                    throttle = Instant::now();
                    progress(ScanProgress { folder: None, found, done: done + in_batch, total });
                }
                if Instant::now() > log_at {
                    log_at = Instant::now() + LOG_EVERY;
                    self.log.add(&format!("still reading, {} of {total}", done + in_batch));
                }
                !cancelled()
            })?;
            done += outcomes.iter().filter(|outcome| !matches!(outcome, Outcome::Skipped)).count();
            let mut unread = Vec::new();
            let mut slow = Vec::new();
            {
                let mut conn = self.writer();
                let tx = conn.transaction()?;
                for (file, outcome) in batch.into_iter().zip(outcomes) {
                    let result = match outcome {
                        Outcome::Done(result, time) => {
                            if time > SLOW_FILE {
                                self.log.add(&format!("slow, {time:?}: {}", file.path));
                            }
                            result
                        }
                        Outcome::Crashed => Err(Error::Tags("the file is damaged".into())),
                        Outcome::TooSlow => {
                            slow.push(file.path.clone());
                            Err(Error::Tags("reading the file took too long".into()))
                        }
                        Outcome::Skipped => {
                            report.cancelled = true;
                            continue;
                        }
                    };
                    match result {
                        Ok((tags, art_key)) => {
                            match store(&tx, &file.path, file.mtime_ms, file.size, &tags, art_key.as_deref())?
                            {
                                Stored::Added => report.added += 1,
                                Stored::Updated => report.updated += 1,
                                Stored::Moved => {
                                    report.moved += 1;
                                    report.missing = report.missing.saturating_sub(1);
                                }
                            }
                        }
                        Err(e @ Error::Tags(_)) => {
                            let reason = e.to_string();
                            self.log.add(&format!("failed, {reason}: {}", file.path));
                            broken.insert(file.path.clone(), (file.mtime_ms, file.size, reason.clone()));
                            report.failed.push((file.path, reason));
                        }
                        Err(e) => unread.push((file.path, e.to_string())),
                    }
                }
                tx.commit()?;
            }
            progress(ScanProgress { folder: None, found, done, total });
            if report.cancelled {
                break;
            }
            slow_files += slow.len();
            if slow_files >= MAX_SLOW_FILES {
                let dead: Vec<_> =
                    roots.iter().filter(|root| slow.iter().any(|f| is_under(f, root))).collect();
                changed.retain(|file| !dead.iter().any(|root| is_under(&file.path, root)));
                for root in dead {
                    self.log.add(&format!("gave up on {root}, too many slow files"));
                    report.unreadable.push((root.clone(), "the drive hardly responds".into()));
                }
                slow_files = 0;
            }
            if !unread.is_empty() {
                let lost: Vec<String> = roots
                    .iter()
                    .filter(|root| !report.unavailable.contains(root) && !self.is_connected(root, PATIENCE))
                    .cloned()
                    .collect();
                if !lost.is_empty() {
                    self.log.add(&format!("unplugged while reading: {lost:?}"));
                    report.unavailable.extend(lost);
                    self.set_unavailable(report.unavailable.clone());
                    changed.retain(|file| !is_under_any(&file.path, &report.unavailable));
                }
                unread.retain(|(path, _)| !is_under_any(path, &report.unavailable));
                report.failed.extend(unread);
            }
            batch_size = match started.elapsed() < BATCH_TIME {
                true => (batch_size * 2).min(LARGEST_BATCH),
                false => (batch_size / 2).max(FIRST_BATCH),
            };
        }
        *self.broken_files.lock().unwrap_or_else(|e| e.into_inner()) = broken;
        if !report.cancelled {
            self.recheck_own_files()?;
        }
        Ok(report)
    }

    fn known_files(&self) -> Result<HashMap<String, Known>> {
        let conn = self.reader();
        let mut stmt = conn.prepare(
            "SELECT path, id, mtime_ms, size, missing FROM tracks
             WHERE id NOT IN (SELECT track_id FROM remote_tracks WHERE own_duration_ms IS NULL)",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get(0)?, Known { id: r.get(1)?, mtime_ms: r.get(2)?, size: r.get(3)?, missing: r.get(4)? }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn set_missing(&self, ids: &[i64], missing: bool) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare("UPDATE tracks SET missing = ?2 WHERE id = ?1")?;
            for id in ids {
                stmt.execute(params![id, missing])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// Writes one file's tags, reusing the existing row for the path, or the row of a missing file
/// that this one is a moved copy of.
pub(crate) fn store(
    conn: &Connection,
    path: &str,
    mtime_ms: i64,
    size: i64,
    tags: &Tags,
    art_key: Option<&str>,
) -> Result<Stored> {
    let existing: Option<i64> = conn
        .prepare_cached("SELECT id FROM tracks WHERE path = ?1")?
        .query_row([path], |r| r.get(0))
        .optional()?;
    let (id, outcome) = match existing {
        Some(id) => (Some(id), Stored::Updated),
        None => {
            let moved: Option<i64> = conn
                .prepare_cached(
                    "SELECT id FROM tracks
                     WHERE missing = 1 AND size = ?1 AND duration_ms = ?2
                       -- A file that is also on the desktop is listed with the tags from there.
                       AND ((title = ?3 AND artist = ?4 AND album = ?5)
                            OR (mtime_ms = ?6 AND id IN (SELECT track_id FROM remote_tracks)))
                       AND id NOT IN (SELECT track_id FROM remote_tracks WHERE own_duration_ms IS NULL)
                     LIMIT 1",
                )?
                .query_row(
                    params![size, tags.duration_ms, tags.title, tags.artist, tags.album, mtime_ms],
                    |r| r.get(0),
                )
                .optional()?;
            match moved {
                Some(id) => (Some(id), Stored::Moved),
                None => (None, Stored::Added),
            }
        }
    };
    conn.prepare_cached(
        "INSERT INTO tracks (
             id, path, mtime_ms, size, title, artist, album, album_artist, genre, year, track_no,
             disc_no, duration_ms, art_key, track_gain_db, album_gain_db,
             title_sort, artist_sort, album_sort)
         VALUES (
             :id, :path, :mtime_ms, :size, :title, :artist, :album, :album_artist, :genre, :year,
             :track_no, :disc_no, :duration_ms, :art_key, :track_gain_db, :album_gain_db,
             :title_sort, :artist_sort, :album_sort)
         ON CONFLICT (id) DO UPDATE SET
             path = excluded.path, mtime_ms = excluded.mtime_ms, size = excluded.size,
             title = excluded.title, artist = excluded.artist, album = excluded.album,
             album_artist = excluded.album_artist, genre = excluded.genre, year = excluded.year,
             track_no = excluded.track_no, disc_no = excluded.disc_no,
             duration_ms = excluded.duration_ms, art_key = excluded.art_key,
             track_gain_db = excluded.track_gain_db, album_gain_db = excluded.album_gain_db,
             title_sort = excluded.title_sort, artist_sort = excluded.artist_sort,
             album_sort = excluded.album_sort, missing = 0",
    )?
    .execute(named_params! {
        ":id": id,
        ":path": path,
        ":mtime_ms": mtime_ms,
        ":size": size,
        ":title": tags.title,
        ":artist": tags.artist,
        ":album": tags.album,
        ":album_artist": tags.album_artist,
        ":genre": tags.genre,
        ":year": tags.year,
        ":track_no": tags.track_no,
        ":disc_no": tags.disc_no,
        ":duration_ms": tags.duration_ms,
        ":art_key": art_key,
        ":track_gain_db": tags.track_gain_db,
        ":album_gain_db": tags.album_gain_db,
        ":title_sort": sort_key(&tags.title),
        ":artist_sort": sort_key(&tags.artist),
        ":album_sort": sort_key(&tags.album),
    })?;
    Ok(outcome)
}

fn read_file(file: &FileInfo, art: &ArtStore, folder_art: &FolderArt) -> Result<(Tags, Option<String>)> {
    let path = Path::new(&file.path);
    let mut tags = tags::read(path)?;
    // A broken picture is no reason to reject the song.
    let art_key = match tags.cover.take().and_then(|c| art.add(&c).ok()) {
        Some(key) => Some(key),
        None => path.parent().and_then(|dir| cover_of(dir, art, folder_art)),
    };
    Ok((tags, art_key))
}

fn cover_of(dir: &Path, art: &ArtStore, known: &FolderArt) -> Option<String> {
    let lock = || known.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(key) = lock().get(dir) {
        return key.clone();
    }
    let key = tags::folder_cover(dir).and_then(|c| art.add(&c).ok());
    lock().insert(dir.to_owned(), key.clone());
    key
}

/// What a folder holds.
#[derive(Default)]
struct Walk {
    files: Vec<FileInfo>,
    failed: Vec<(String, String)>,
    unreadable: Vec<(String, String)>,
}

/// How far a walk has come.
#[derive(Default)]
struct WalkPosition {
    steps: AtomicUsize,
    found: AtomicUsize,
    folder: Mutex<String>,
    stop: AtomicBool,
}

fn walk(folder: &str, position: &WalkPosition) -> Walk {
    let mut found = Walk::default();
    let entries = WalkDir::new(folder).follow_links(true).into_iter();
    for entry in entries.filter_entry(|entry| entry.depth() == 0 || !is_system_file(entry.file_name())) {
        if position.stop.load(Ordering::Relaxed) {
            break;
        }
        position.steps.fetch_add(1, Ordering::Relaxed);
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                // Links in a circle and links to nothing are no loss.
                let reason = e.io_error().filter(|e| e.kind() != ErrorKind::NotFound).map(|e| e.to_string());
                if let (Some(path), Some(reason)) = (e.path(), reason) {
                    found.unreadable.push((path.to_string_lossy().into_owned(), reason));
                }
                continue;
            }
        };
        let path = entry.path();
        if entry.file_type().is_dir() {
            *position.folder.lock().unwrap_or_else(|e| e.into_inner()) = path.to_string_lossy().into_owned();
        } else if entry.file_type().is_file() && tags::is_audio(path) {
            match std::fs::metadata(path).map_err(Error::from).and_then(|meta| file_info(path, &meta)) {
                Ok(file) => found.files.push(file),
                Err(e) => found.failed.push((path.to_string_lossy().into_owned(), e.to_string())),
            }
            position.found.store(found.files.len(), Ordering::Relaxed);
        }
    }
    found
}

/// Files and folders that only a system has a use for.
pub(crate) fn is_system_file(name: &OsStr) -> bool {
    // macOS puts a `._` file next to every file on a USB stick, with the same extension.
    name.to_str().is_some_and(|name| {
        name.starts_with("._")
            || name.starts_with(".Trash-")
            || SYSTEM_FOLDERS.iter().any(|folder| folder.eq_ignore_ascii_case(name))
    })
}

fn file_info(path: &Path, meta: &std::fs::Metadata) -> Result<FileInfo> {
    Ok(FileInfo { path: unicode(path)?, mtime_ms: mtime_ms(meta), size: meta.len() as i64 })
}

pub(crate) fn mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

pub(crate) fn unicode(path: &Path) -> Result<String> {
    path.to_str().map(str::to_owned).ok_or_else(|| Error::NonUnicodePath(path.to_string_lossy().into_owned()))
}
