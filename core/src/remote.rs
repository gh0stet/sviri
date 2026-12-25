//! Phone side of sync: tracks that live on the desktop.
//!
//! They are ordinary rows in `tracks`, so lists, search and playlists treat them like any other.
//! `remote_tracks` holds what is special about them.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::catalog::{CatalogChanges, CatalogTrack, file_version};
use crate::index::store;
use crate::model::Track;
use crate::tags::Tags;
use crate::uploads::ONLY_HERE;
use crate::{Error, Library, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTrack {
    /// Id in this library.
    pub id: i64,
    /// Id in the desktop's library. `None` if the desktop no longer has the track.
    pub remote_id: Option<i64>,
    pub version: String,
    pub extension: String,
    pub size: i64,
    /// The user wants it offline.
    pub wanted: bool,
    /// The complete local copy, which may be older than `version`.
    pub file: Option<PathBuf>,
    /// `file` belongs to the user and was not downloaded, so it is never deleted.
    pub own_file: bool,
}

/// Where the sound of a track is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// An ordinary file on this device that the app did not download.
    Own,
    /// The same, waiting to be copied to the desktop.
    Uploading,
    /// The user's own file, and the desktop has the song too.
    Both,
    /// Only on the desktop.
    Desktop,
    /// Only on the desktop, and waiting to be downloaded.
    Waiting,
    Downloaded,
}

/// See [`Library::playable_elsewhere`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayableTrack {
    pub track: Track,
    /// Version of the file on this device, see [`file_version`].
    pub version: String,
    /// `None` if the desktop does not have it.
    pub remote_id: Option<i64>,
}

/// What this device holds of the desktop's music.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OfflineSummary {
    pub downloaded: usize,
    pub downloaded_bytes: i64,
    /// Tracks that are only on the desktop, including those waiting.
    pub not_downloaded: usize,
    pub not_downloaded_bytes: i64,
    /// Tracks for [`Library::pending_downloads`].
    pub waiting: usize,
    /// The user's own songs that the desktop does not have. All of them without a desktop.
    pub only_here: usize,
    pub only_here_bytes: i64,
}

const REMOTE_COLUMNS: &str = "r.track_id, iif(r.gone, NULL, r.remote_id), r.version, r.extension, t.size, \
                              r.wanted, iif(r.local_version IS NULL AND r.own_duration_ms IS NULL, NULL, t.path), \
                              r.own_duration_ms IS NOT NULL";

fn remote_track(r: &Row) -> rusqlite::Result<RemoteTrack> {
    Ok(RemoteTrack {
        id: r.get(0)?,
        remote_id: r.get(1)?,
        version: r.get(2)?,
        extension: r.get(3)?,
        size: r.get(4)?,
        wanted: r.get(5)?,
        file: r.get::<_, Option<String>>(6)?.map(PathBuf::from),
        own_file: r.get(7)?,
    })
}

impl Library {
    /// Library id and cursor to send with the next catalog request.
    pub fn sync_position(&self) -> Result<(String, i64)> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached("SELECT library_id, catalog_cursor FROM sync_source")?;
        Ok(stmt.query_row([], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.unwrap_or_default())
    }

    /// Applies all pages of one sync at once. `changes` holds every page joined together.
    pub fn apply_catalog(&self, changes: &CatalogChanges) -> Result<()> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        if changes.reset {
            // The desktop's ids mean nothing now. Rows stay, so that the songs can be recognized.
            release_desktop(&tx)?;
        }
        {
            // The user's own file stays, as a purely local one.
            let mut release =
                tx.prepare("DELETE FROM remote_tracks WHERE remote_id = ?1 AND own_duration_ms IS NOT NULL")?;
            let mut gone = tx.prepare("UPDATE remote_tracks SET gone = 1 WHERE remote_id = ?1")?;
            for id in &changes.removed {
                release.execute([id])?;
                gone.execute([id])?;
            }
        }
        for track in &changes.changed {
            apply_track(&tx, track)?;
            tx.prepare_cached("UPDATE remote_tracks SET file = ?2 WHERE remote_id = ?1")?
                .execute(params![track.id, track.file])?;
        }
        hide_gone(&tx)?;
        tx.execute(
            "INSERT INTO sync_source (id, library_id, catalog_cursor) VALUES (1, ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET
                 library_id = excluded.library_id, catalog_cursor = excluded.catalog_cursor",
            params![changes.library, changes.cursor],
        )?;
        if changes.reset {
            tx.execute("UPDATE sync_source SET pulled = 0, pushed = 0", [])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Hides everything from the desktop that has no local copy. Pairing again brings it back
    /// with the same ids.
    pub fn forget_desktop(&self) -> Result<()> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        release_desktop(&tx)?;
        tx.execute("DELETE FROM sync_source", [])?;
        tx.execute("DELETE FROM uploads", [])?;
        hide_gone(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// `None` if the track is not from a desktop.
    pub fn remote_track(&self, id: i64) -> Result<Option<RemoteTrack>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {REMOTE_COLUMNS} FROM remote_tracks r JOIN tracks t ON t.id = r.track_id
             WHERE r.track_id = ?1"
        ))?;
        Ok(stmt.query_row([id], remote_track).optional()?)
    }

    /// The tracks among `ids` that another device can play, in their order, with the id in the
    /// desktop's library for those it has.
    pub fn playable_elsewhere(&self, ids: &[i64]) -> Result<Vec<PlayableTrack>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT t.size, t.mtime_ms, iif(r.gone, NULL, r.remote_id)
             FROM tracks t LEFT JOIN remote_tracks r ON r.track_id = t.id WHERE t.id = ?1",
        )?;
        let mut about = Vec::with_capacity(ids.len());
        for id in ids {
            let row = stmt.query_row([id], |r| Ok((file_version(r.get(0)?, r.get(1)?), r.get(2)?)));
            about.extend(row.optional()?);
        }
        drop(stmt);
        drop(conn);
        // Both skip exactly the ids that do not exist.
        let tracks = self.tracks(ids)?.into_iter().zip(about);
        let tracks = tracks.map(|(track, (version, remote_id))| PlayableTrack { track, version, remote_id });
        Ok(tracks.filter(|t| t.remote_id.is_some() || !t.track.path.starts_with(PLACEHOLDER)).collect())
    }

    /// The track with this id in the desktop's library.
    pub fn track_from_desktop(&self, remote_id: i64) -> Result<Option<i64>> {
        let ids =
            self.ids("SELECT track_id FROM remote_tracks WHERE remote_id = ?1 AND NOT gone", [remote_id]);
        Ok(ids?.pop())
    }

    /// Marks tracks for download, or removes their local copies. Tracks that are not from a
    /// desktop are ignored.
    pub fn set_offline(&self, ids: &[i64], offline: bool) -> Result<()> {
        let mut files = Vec::new();
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        {
            let mut want = tx.prepare("UPDATE remote_tracks SET wanted = ?2 WHERE track_id = ?1")?;
            let mut copy = tx.prepare(
                "SELECT t.path FROM remote_tracks r JOIN tracks t ON t.id = r.track_id
                 WHERE r.track_id = ?1 AND r.local_version IS NOT NULL",
            )?;
            let mut forget =
                tx.prepare("UPDATE remote_tracks SET local_version = NULL WHERE track_id = ?1")?;
            for id in ids {
                want.execute(params![id, offline])?;
                if !offline && let Some(file) = copy.query_row([id], |r| r.get::<_, String>(0)).optional()? {
                    forget.execute([id])?;
                    set_path(&tx, *id, &placeholder(*id))?;
                    files.push(file);
                }
            }
        }
        hide_gone(&tx)?;
        tx.commit()?;
        drop(conn);
        // A file that cannot be deleted now is swept up by the next start of the sync client.
        for file in files {
            let _ = std::fs::remove_file(file);
        }
        Ok(())
    }

    /// Tracks the user wants offline that have no current local copy.
    pub fn pending_downloads(&self) -> Result<Vec<RemoteTrack>> {
        self.remote_tracks(
            "r.wanted AND NOT r.gone AND r.local_version IS NOT r.version AND r.own_duration_ms IS NULL
             ORDER BY r.track_id",
        )
    }

    /// Where the sound of a track is. Fast enough for every row of a list.
    pub fn availability(&self, id: i64) -> Result<Availability> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT CASE WHEN own_duration_ms IS NOT NULL THEN 4
                         WHEN local_version IS NOT NULL THEN 3
                         WHEN wanted THEN 2 ELSE 1 END
             FROM remote_tracks WHERE track_id = ?1
             UNION ALL SELECT 5 FROM uploads WHERE track_id = ?1",
        )?;
        let state: Option<i64> = stmt.query_row([id], |r| r.get(0)).optional()?;
        Ok(match state {
            Some(1) => Availability::Desktop,
            Some(2) => Availability::Waiting,
            Some(3) => Availability::Downloaded,
            Some(4) => Availability::Both,
            Some(5) => Availability::Uploading,
            _ => Availability::Own,
        })
    }

    pub fn offline_summary(&self) -> Result<OfflineSummary> {
        let conn = self.reader();
        let (only_here, only_here_bytes) = conn
            .prepare_cached(&format!(
                "SELECT count(*), coalesce(sum(t.size), 0) FROM tracks t WHERE {ONLY_HERE}"
            ))?
            .query_row([], |r| Ok((r.get::<_, i64>(0)? as usize, r.get(1)?)))?;
        let mut stmt = conn.prepare_cached(
            "SELECT count(r.local_version), coalesce(sum(iif(r.local_version IS NULL, 0, t.size)), 0),
                    count(*) - count(r.local_version),
                    coalesce(sum(iif(r.local_version IS NULL, t.size, 0)), 0),
                    coalesce(sum(r.wanted AND NOT r.gone AND r.local_version IS NOT r.version), 0)
             FROM remote_tracks r JOIN tracks t ON t.id = r.track_id
             WHERE NOT t.missing AND r.own_duration_ms IS NULL",
        )?;
        Ok(stmt.query_row([], |r| {
            Ok(OfflineSummary {
                downloaded: r.get::<_, i64>(0)? as usize,
                downloaded_bytes: r.get(1)?,
                not_downloaded: r.get::<_, i64>(2)? as usize,
                not_downloaded_bytes: r.get(3)?,
                waiting: r.get::<_, i64>(4)? as usize,
                only_here,
                only_here_bytes,
            })
        })?)
    }

    /// Tracks that are only on the desktop.
    pub fn tracks_not_downloaded(&self) -> Result<Vec<i64>> {
        self.ids(
            "SELECT track_id FROM remote_tracks
             WHERE NOT gone AND local_version IS NULL AND own_duration_ms IS NULL",
            [],
        )
    }

    /// All tracks with a downloaded copy.
    pub fn downloaded_tracks(&self) -> Result<Vec<RemoteTrack>> {
        self.remote_tracks("r.local_version IS NOT NULL ORDER BY r.track_id")
    }

    /// Records a finished download and deletes the copy it replaces. Returns false if the user no
    /// longer wants the track, in which case `file` is not used.
    pub fn finish_download(&self, id: i64, version: &str, file: &Path) -> Result<bool> {
        let new = file.to_str().ok_or_else(|| Error::NonUnicodePath(file.to_string_lossy().into_owned()))?;
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        let old: Option<Option<String>> = tx
            .query_row(
                "SELECT iif(r.local_version IS NULL, NULL, t.path)
                 FROM remote_tracks r JOIN tracks t ON t.id = r.track_id
                 WHERE r.track_id = ?1 AND r.wanted",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(old) = old else { return Ok(false) };
        tx.execute("UPDATE remote_tracks SET local_version = ?2 WHERE track_id = ?1", params![id, version])?;
        set_path(&tx, id, new)?;
        // The desktop may have removed the track while it was downloading.
        tx.execute("UPDATE tracks SET missing = 0 WHERE id = ?1 AND missing", [id])?;
        tx.commit()?;
        drop(conn);
        if let Some(old) = old.filter(|old| old != new) {
            let _ = std::fs::remove_file(old);
        }
        Ok(true)
    }

    /// Corrects where the local copy of a track is. `None` if it is lost.
    pub fn set_downloaded_file(&self, id: i64, file: Option<&Path>) -> Result<()> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        match file {
            Some(file) => {
                let unicode = || Error::NonUnicodePath(file.to_string_lossy().into_owned());
                set_path(&tx, id, file.to_str().ok_or_else(unicode)?)?;
            }
            None => {
                tx.execute("UPDATE remote_tracks SET local_version = NULL WHERE track_id = ?1", [id])?;
                set_path(&tx, id, &placeholder(id))?;
                hide_gone(&tx)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Covers of remote tracks that have no thumbnail here yet.
    pub fn missing_covers(&self) -> Result<Vec<String>> {
        let keys: Vec<String> = {
            let conn = self.reader();
            let mut stmt = conn.prepare(
                "SELECT DISTINCT t.art_key FROM remote_tracks r JOIN tracks t ON t.id = r.track_id
                 WHERE t.art_key IS NOT NULL AND NOT t.missing",
            )?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        Ok(keys.into_iter().filter(|key| !self.cover_path(key).exists()).collect())
    }

    /// Stores a thumbnail made by another device.
    pub fn add_cover(&self, art_key: &str, jpeg: &[u8]) -> Result<()> {
        self.art.add_thumbnail(art_key, jpeg)
    }

    fn remote_tracks(&self, condition: &str) -> Result<Vec<RemoteTrack>> {
        let conn = self.reader();
        let mut stmt = conn.prepare(&format!(
            "SELECT {REMOTE_COLUMNS} FROM remote_tracks r JOIN tracks t ON t.id = r.track_id
             WHERE {condition}"
        ))?;
        let rows = stmt.query_map([], remote_track)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// Lets go of the desktop's ids. The user's own files become purely local again.
fn release_desktop(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM remote_tracks WHERE own_duration_ms IS NOT NULL", [])?;
    conn.execute("UPDATE remote_tracks SET remote_id = NULL, gone = 1", [])?;
    Ok(())
}

fn apply_track(conn: &Connection, track: &CatalogTrack) -> Result<()> {
    if crate::own_files::apply(conn, track)? {
        return Ok(());
    }
    let known: Option<i64> = conn
        .prepare_cached("SELECT track_id FROM remote_tracks WHERE remote_id = ?1")?
        .query_row([track.id], |r| r.get(0))
        .optional()?;
    let known = match known {
        Some(id) => Some(id),
        None => recognize(conn, track)?,
    };
    let path = match known {
        Some(id) => {
            let downloaded: Option<String> = conn
                .prepare_cached(
                    "SELECT t.path FROM remote_tracks r JOIN tracks t ON t.id = r.track_id
                     WHERE r.track_id = ?1 AND r.local_version IS NOT NULL",
                )?
                .query_row([id], |r| r.get(0))
                .optional()?;
            match downloaded {
                Some(path) => path,
                None => {
                    set_path(conn, id, &placeholder(id))?;
                    placeholder(id)
                }
            }
        }
        None => "remote:new".to_owned(),
    };
    let tags = Tags {
        title: track.title.clone(),
        artist: track.artist.clone(),
        album: track.album.clone(),
        album_artist: track.album_artist.clone(),
        genre: track.genre.clone(),
        year: track.year,
        track_no: track.track_no,
        disc_no: track.disc_no,
        duration_ms: track.duration_ms,
        track_gain_db: track.track_gain_db,
        album_gain_db: track.album_gain_db,
        ..Tags::default()
    };
    store(conn, &path, 0, track.size, &tags, track.art_key.as_deref())?;
    let id = match known {
        Some(id) => id,
        None => {
            let id = conn
                .prepare_cached("SELECT id FROM tracks WHERE path = ?1")?
                .query_row([&path], |r| r.get(0))?;
            set_path(conn, id, &placeholder(id))?;
            id
        }
    };
    conn.prepare_cached("UPDATE tracks SET added_at = ?2 WHERE id = ?1")?.execute((id, track.added_at))?;
    conn.prepare_cached(
        "INSERT INTO remote_tracks (track_id, remote_id, version, extension) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (track_id) DO UPDATE SET
             remote_id = excluded.remote_id, version = excluded.version,
             extension = excluded.extension, gone = 0",
    )?
    .execute(params![id, track.id, track.version, track.extension])?;
    Ok(())
}

/// Finds the row of a song that this library had before under another identity: from a desktop
/// whose database was replaced, or as a local file that is gone. Keeps playlists and history.
fn recognize(conn: &Connection, track: &CatalogTrack) -> Result<Option<i64>> {
    let id = conn
        .prepare_cached(
            "SELECT t.id FROM tracks t LEFT JOIN remote_tracks r ON r.track_id = t.id
             WHERE t.size = ?1 AND t.duration_ms = ?2 AND t.title = ?3 AND t.artist = ?4 AND t.album = ?5
               AND iif(r.track_id IS NULL, t.missing, r.gone)
             ORDER BY r.local_version IS NULL LIMIT 1",
        )?
        .query_row(params![track.size, track.duration_ms, track.title, track.artist, track.album], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(id)
}

/// Hides tracks that are neither on the desktop nor here.
fn hide_gone(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE tracks SET missing = 1
         WHERE NOT missing AND id IN (SELECT track_id FROM remote_tracks 
                                      WHERE gone AND local_version IS NULL AND own_duration_ms IS NULL)",
        [],
    )?;
    Ok(())
}

const PLACEHOLDER: &str = "remote:";

/// Path of a track that has no local copy. Unique, and never a real file.
pub(crate) fn placeholder(id: i64) -> String {
    format!("{PLACEHOLDER}{id}")
}

fn set_path(conn: &Connection, id: i64, path: &str) -> Result<()> {
    conn.prepare_cached("UPDATE tracks SET path = ?2 WHERE id = ?1 AND path <> ?2")?.execute((id, path))?;
    Ok(())
}
