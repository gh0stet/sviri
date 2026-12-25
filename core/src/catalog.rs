//! Desktop side of sync: what changed in the library since a phone last asked.

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::discover::Roots;
use crate::{Library, Result};

/// Everything a phone needs to list, search and play a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogTrack {
    pub id: i64,
    /// Changes whenever the file does. See [`file_version`].
    pub version: String,
    pub extension: String,
    pub size: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub year: Option<i64>,
    pub track_no: Option<i64>,
    pub disc_no: Option<i64>,
    pub duration_ms: i64,
    pub art_key: Option<String>,
    pub track_gain_db: Option<f64>,
    pub album_gain_db: Option<f64>,
    pub added_at: i64,
    /// Where the file is, from the library folder on, with `/` between the names. What is above
    /// that folder stays private. Missing from an older desktop.
    #[serde(default)]
    pub file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogChanges {
    /// Identifies the desktop's database. A new database means the old cursor is meaningless.
    pub library: String,
    /// The changes start from nothing, because the cursor that was sent cannot be continued.
    pub reset: bool,
    pub changed: Vec<CatalogTrack>,
    pub removed: Vec<i64>,
    /// Send this next time.
    pub cursor: i64,
    pub more: bool,
}

/// Cheap fingerprint to notice that a file changed. Not proof of its content.
pub fn file_version(size: i64, mtime_ms: i64) -> String {
    format!("{size:x}-{mtime_ms:x}")
}

/// Version of a file as it is on disk now, in the same form as [`CatalogTrack::version`].
pub fn version_on_disk(meta: &std::fs::Metadata) -> String {
    file_version(meta.len() as i64, crate::index::mtime_ms(meta))
}

impl Library {
    /// Up to `limit` tracks that changed after `cursor`, oldest change first. Pass an empty
    /// `library` and 0 for a first sync.
    pub fn catalog_since(&self, library: &str, cursor: i64, limit: usize) -> Result<CatalogChanges> {
        let roots = Roots::new(self.folders()?);
        let conn = self.reader();
        let id = device_id(&conn)?;
        let newest: i64 =
            conn.query_row("SELECT coalesce(max(revision), 0) FROM track_changes", [], |r| r.get(0))?;
        let reset = library != id || cursor > newest;
        let mut page = CatalogChanges {
            library: id,
            reset,
            changed: Vec::new(),
            removed: Vec::new(),
            cursor: if reset { 0 } else { cursor },
            more: false,
        };
        // Tracks that this library itself got from another desktop are not passed on.
        let mut stmt = conn.prepare_cached(
            "SELECT c.track_id, c.revision, coalesce(t.missing, 1), t.path, t.mtime_ms, t.size, t.title,
                    t.artist, t.album, t.album_artist, t.genre, t.year, t.track_no, t.disc_no,
                    t.duration_ms, t.art_key, t.track_gain_db, t.album_gain_db, t.added_at
             FROM track_changes c LEFT JOIN tracks t ON t.id = c.track_id
             WHERE c.revision > ?1 AND c.track_id NOT IN (SELECT track_id FROM remote_tracks)
             ORDER BY c.revision LIMIT ?2",
        )?;
        let mut rows = stmt.query((page.cursor, limit as i64 + 1))?;
        while let Some(r) = rows.next()? {
            if page.changed.len() + page.removed.len() == limit {
                page.more = true;
                break;
            }
            page.cursor = r.get(1)?;
            if r.get(2)? {
                page.removed.push(r.get(0)?);
                continue;
            }
            let path: String = r.get(3)?;
            let size = r.get(5)?;
            page.changed.push(CatalogTrack {
                id: r.get(0)?,
                version: file_version(size, r.get(4)?),
                extension: extension(&path),
                size,
                title: r.get(6)?,
                artist: r.get(7)?,
                album: r.get(8)?,
                album_artist: r.get(9)?,
                genre: r.get(10)?,
                year: r.get(11)?,
                track_no: r.get(12)?,
                disc_no: r.get(13)?,
                duration_ms: r.get(14)?,
                art_key: r.get(15)?,
                track_gain_db: r.get(16)?,
                album_gain_db: r.get(17)?,
                added_at: r.get(18)?,
                file: Some(roots.shown(&path)),
            });
        }
        Ok(page)
    }

    /// Random id of this installation. The same until the database is deleted.
    pub fn device_id(&self) -> Result<String> {
        device_id(&self.reader())
    }

    /// Path of a track that belongs to this library. `None` for unknown ids and for tracks that
    /// came from another desktop.
    pub fn own_file(&self, id: i64) -> Result<Option<String>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT path FROM tracks WHERE id = ?1 AND id NOT IN (SELECT track_id FROM remote_tracks)",
        )?;
        Ok(stmt.query_row([id], |r| r.get(0)).optional()?)
    }
}

fn device_id(conn: &Connection) -> Result<String> {
    Ok(conn.query_row("SELECT lower(hex(uid)) FROM device", [], |r| r.get(0))?)
}

fn extension(path: &str) -> String {
    let extension = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or_default();
    extension.to_ascii_lowercase()
}
