//! Copying the phone's own songs to the desktop. The phone keeps a queue, and the desktop looks for
//! songs it already has and takes in new files.

use std::path::{Path, PathBuf};

use rusqlite::params;

use crate::own_files::LENGTH_TOLERANCE_MS;
use crate::{Library, Result, Sound, sound, version_on_disk};

/// A song that waits to be copied to the desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub track: i64,
    pub file: PathBuf,
    pub size: i64,
    pub duration_ms: i64,
}

/// The user's own songs that the paired desktop does not have, as far as this phone knows.
pub(crate) const ONLY_HERE: &str = "NOT t.missing AND t.id NOT IN (SELECT track_id FROM remote_tracks)";

impl Library {
    /// Marks tracks to be copied to the desktop. Those that are on both devices are left out.
    pub fn queue_uploads(&self, ids: &[i64]) -> Result<()> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(&format!(
                "INSERT OR IGNORE INTO uploads SELECT t.id FROM tracks t WHERE t.id = ?1 AND {ONLY_HERE}"
            ))?;
            for id in ids {
                stmt.execute([id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Songs that still have to be copied.
    pub fn pending_uploads(&self) -> Result<Vec<Upload>> {
        let conn = self.reader();
        let mut stmt = conn.prepare(&format!(
            "SELECT t.id, t.path, t.size, t.duration_ms FROM uploads u JOIN tracks t ON t.id = u.track_id
             WHERE {ONLY_HERE} ORDER BY t.id"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok(Upload {
                track: r.get(0)?,
                file: r.get::<_, String>(1)?.into(),
                size: r.get(2)?,
                duration_ms: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Takes a track off the list, because it was copied or cannot be.
    pub fn finish_upload(&self, id: i64) -> Result<()> {
        self.writer().execute("DELETE FROM uploads WHERE track_id = ?1", [id])?;
        Ok(())
    }

    pub fn cancel_uploads(&self) -> Result<()> {
        self.writer().execute("DELETE FROM uploads", [])?;
        Ok(())
    }

    /// The user's own songs that are not on the desktop.
    pub fn tracks_only_here(&self) -> Result<Vec<i64>> {
        self.ids(&format!("SELECT t.id FROM tracks t WHERE {ONLY_HERE}"), [])
    }

    /// A track of this library with this sound. Reads the files that it could be, once.
    pub fn find_sound(&self, sound: &str, duration_ms: i64, extension: &str) -> Result<Option<i64>> {
        let candidates = {
            let conn = self.reader();
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT t.id FROM tracks t LEFT JOIN sounds s ON s.track_id = t.id
                 WHERE {ONLY_HERE} AND t.duration_ms BETWEEN ?1 - {LENGTH_TOLERANCE_MS} AND ?1 + {LENGTH_TOLERANCE_MS}
                   AND t.path LIKE '%.' || ?2
                 ORDER BY s.sound = ?3 DESC"
            ))?;
            let rows = stmt.query_map(params![duration_ms, extension, sound], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<Vec<i64>>>()?
        };
        // One that cannot be read is no match.
        let same = |id: &i64| matches!(self.own_sound(*id), Ok(Some(s)) if s.sound == sound);
        Ok(candidates.into_iter().find(same))
    }

    /// Moves a new file to `target` with `place`, and adds it to the library. `sound` is what it
    /// sounds like. Returns its id. Waits for a running scan, which could otherwise take the file
    /// for a deleted one.
    pub fn add_file(
        &self,
        target: &Path,
        sound: &str,
        place: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<i64> {
        let _guard = self.scanning.lock().unwrap_or_else(|e| e.into_inner());
        place()?;
        let path = target
            .to_str()
            .ok_or_else(|| crate::Error::NonUnicodePath(target.to_string_lossy().into_owned()))?;
        self.reindex(path)?;
        let id = self.reader().query_row("SELECT id FROM tracks WHERE path = ?1", [path], |r| r.get(0))?;
        let version = version_on_disk(&std::fs::metadata(target)?);
        self.save_sound(id, &Sound { version, sound: sound.to_owned() })?;
        Ok(id)
    }
}

/// What a file that is not in the library sounds like, as in [`Sound::sound`]. Fails if it is not
/// a song that this app can read.
pub fn sound_of_song(file: &Path) -> Result<String> {
    crate::tags::read(file)?;
    sound::listen(file)
}
