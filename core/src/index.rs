use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension, named_params, params};
use walkdir::WalkDir;

use crate::tags::{self, Tags};
use crate::text::sort_key;
use crate::{Error, Library, Result};

/// Files read and committed together. Small enough that new music shows up while a scan runs.
const BATCH: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanProgress {
    /// New or changed files handled so far.
    pub done: usize,
    /// New or changed files in total. Unchanged files are not counted.
    pub total: usize,
}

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
    pub cancelled: bool,
}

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

pub(crate) enum Outcome {
    Added,
    Updated,
    Moved,
}

impl Library {
    pub fn folders(&self) -> Result<Vec<String>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached("SELECT path FROM folders ORDER BY path")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds a folder. Call [`Library::scan`] to read it.
    pub fn add_folder(&self, folder: &Path) -> Result<()> {
        let folder = std::path::absolute(folder)?;
        self.writer().execute("INSERT OR IGNORE INTO folders VALUES (?1)", [unicode(&folder)?])?;
        Ok(())
    }

    /// Removes a folder. The next scan hides its tracks.
    pub fn remove_folder(&self, folder: &str) -> Result<()> {
        self.writer().execute("DELETE FROM folders WHERE path = ?1", [folder])?;
        Ok(())
    }

    /// Brings the library up to date with all folders.
    pub fn scan(&self, cancel: &AtomicBool, progress: &(dyn Fn(ScanProgress) + Sync)) -> Result<ScanReport> {
        let _guard = self.scanning.lock().unwrap_or_else(|e| e.into_inner());
        let mut report = ScanReport::default();
        let mut files = Vec::new();
        for folder in self.folders()? {
            if std::fs::read_dir(&folder).is_err() {
                report.unavailable.push(folder);
                continue;
            }
            for entry in WalkDir::new(&folder).follow_links(true).into_iter().flatten() {
                if cancel.load(Ordering::Relaxed) {
                    report.cancelled = true;
                    return Ok(report);
                }
                if entry.file_type().is_file() && tags::is_audio(entry.path()) {
                    match std::fs::metadata(entry.path()) {
                        Ok(meta) => push_file(&mut files, entry.path(), &meta, &mut report),
                        Err(e) => fail(&mut report, entry.path(), e),
                    }
                }
            }
        }
        self.index(files, report, cancel, progress)
    }

    /// Brings the library up to date with an explicit list of files. For Android, where the
    /// system media index lists files faster than walking the storage does.
    ///
    /// The list is the whole library: tracks that are not in it become missing.
    pub fn scan_files(
        &self,
        paths: &[PathBuf],
        cancel: &AtomicBool,
        progress: &(dyn Fn(ScanProgress) + Sync),
    ) -> Result<ScanReport> {
        let _guard = self.scanning.lock().unwrap_or_else(|e| e.into_inner());
        let mut report = ScanReport::default();
        let mut files = Vec::with_capacity(paths.len());
        for path in paths.iter().filter(|p| tags::is_audio(p)) {
            match std::fs::metadata(path) {
                Ok(meta) => push_file(&mut files, path, &meta, &mut report),
                Err(e) => fail(&mut report, path, e),
            }
        }
        self.index(files, report, cancel, progress)
    }

    fn index(
        &self,
        mut files: Vec<FileInfo>,
        mut report: ScanReport,
        cancel: &AtomicBool,
        progress: &(dyn Fn(ScanProgress) + Sync),
    ) -> Result<ScanReport> {
        // Overlapping folders list the same file twice.
        files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        files.dedup_by(|a, b| a.path == b.path);

        let mut known = self.known_files()?;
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
                _ => changed.push(file),
            }
        }

        // What is left in `known` was not found on disk. This runs before new files are added,
        // so that a moved file can take over the row it left behind.
        let gone: Vec<i64> = known
            .iter()
            .filter(|(path, k)| !k.missing && !is_under_any(path, &report.unavailable))
            .map(|(_, k)| k.id)
            .collect();
        report.missing = gone.len();
        self.set_missing(&gone, true)?;
        self.set_missing(&returned, false)?;

        let folder_art = FolderArt::default();
        let total = changed.len();
        let mut done = 0;
        progress(ScanProgress { done, total });
        for batch in changed.chunks(BATCH) {
            if cancel.load(Ordering::Relaxed) {
                report.cancelled = true;
                break;
            }
            let read: Vec<_> = batch.par_iter().map(|f| self.read_file(f, &folder_art)).collect();
            let mut conn = self.writer();
            let tx = conn.transaction()?;
            for (file, result) in batch.iter().zip(read) {
                match result {
                    Ok((tags, art_key)) => {
                        match store(&tx, &file.path, file.mtime_ms, file.size, &tags, art_key.as_deref())? {
                            Outcome::Added => report.added += 1,
                            Outcome::Updated => report.updated += 1,
                            Outcome::Moved => {
                                report.moved += 1;
                                report.missing = report.missing.saturating_sub(1);
                            }
                        }
                    }
                    Err(e) => report.failed.push((file.path.clone(), e.to_string())),
                }
            }
            tx.commit()?;
            done += batch.len();
            progress(ScanProgress { done, total });
        }
        if !report.cancelled {
            self.recheck_own_files()?;
        }
        Ok(report)
    }

    fn read_file(&self, file: &FileInfo, folder_art: &FolderArt) -> Result<(Tags, Option<String>)> {
        let path = Path::new(&file.path);
        let mut tags = tags::read(path)?;
        // A broken picture is no reason to reject the song.
        let art_key = match tags.cover.take().and_then(|c| self.art.add(&c).ok()) {
            Some(key) => Some(key),
            None => path.parent().and_then(|dir| self.folder_art(dir, folder_art)),
        };
        Ok((tags, art_key))
    }

    fn folder_art(&self, dir: &Path, known: &FolderArt) -> Option<String> {
        let lock = || known.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = lock().get(dir) {
            return key.clone();
        }
        let key = tags::folder_cover(dir).and_then(|c| self.art.add(&c).ok());
        lock().insert(dir.to_owned(), key.clone());
        key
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
) -> Result<Outcome> {
    let existing: Option<i64> = conn
        .prepare_cached("SELECT id FROM tracks WHERE path = ?1")?
        .query_row([path], |r| r.get(0))
        .optional()?;
    let (id, outcome) = match existing {
        Some(id) => (Some(id), Outcome::Updated),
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
                Some(id) => (Some(id), Outcome::Moved),
                None => (None, Outcome::Added),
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

fn push_file(files: &mut Vec<FileInfo>, path: &Path, meta: &std::fs::Metadata, report: &mut ScanReport) {
    match unicode(path) {
        Ok(path) => files.push(FileInfo { path, mtime_ms: mtime_ms(meta), size: meta.len() as i64 }),
        Err(e) => fail(report, path, e),
    }
}

fn fail(report: &mut ScanReport, path: &Path, error: impl std::fmt::Display) {
    report.failed.push((path.to_string_lossy().into_owned(), error.to_string()));
}

pub(crate) fn mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

fn unicode(path: &Path) -> Result<String> {
    path.to_str().map(str::to_owned).ok_or_else(|| Error::NonUnicodePath(path.to_string_lossy().into_owned()))
}

fn is_under_any(path: &str, folders: &[String]) -> bool {
    folders.iter().any(|f| Path::new(path).starts_with(f))
}
