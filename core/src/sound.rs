//! Recognizes the same recording in two files, whatever their tags say.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{Library, Result, audio, tags, version_on_disk};

/// What a file sounds like.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sound {
    /// Version of the file, in the form of [`version_on_disk`].
    pub version: String,
    /// Equal for two files when the sound in them is the same, bit for bit. Its form is not fixed:
    /// apps of different versions may find different ones, and then the files count as different.
    pub sound: String,
}

impl Library {
    /// Finds out what the file of a track sounds like. Reads the whole file the first time, and
    /// again when it has changed. `None` for tracks that have no file of the user's own, and when
    /// the file changes meanwhile.
    pub fn own_sound(&self, id: i64) -> Result<Option<Sound>> {
        let Some(path) = self.own_file(id)? else { return Ok(None) };
        let path = Path::new(&path);
        let version = version_on_disk(&std::fs::metadata(path)?);
        if let Some(sound) = self.known_sound(id, &version)? {
            return Ok(Some(Sound { version, sound }));
        }
        let sound = listen(path)?;
        if version_on_disk(&std::fs::metadata(path)?) != version {
            return Ok(None);
        }
        let sound = Sound { version, sound };
        self.save_sound(id, &sound)?;
        Ok(Some(sound))
    }

    /// The sound of `version` of a track, if it was saved.
    pub fn known_sound(&self, id: i64, version: &str) -> Result<Option<String>> {
        let conn = self.reader();
        let mut stmt =
            conn.prepare_cached("SELECT sound FROM sounds WHERE track_id = ?1 AND version = ?2")?;
        Ok(stmt.query_row(params![id, version], |r| r.get(0)).optional()?)
    }

    /// Remembers what a track sounds like, so that no file is read twice for it.
    pub fn save_sound(&self, id: i64, sound: &Sound) -> Result<()> {
        save(&self.writer(), id, sound)
    }
}

fn save(conn: &Connection, id: i64, sound: &Sound) -> Result<()> {
    // The track may have been deleted since.
    conn.execute(
        "INSERT OR REPLACE INTO sounds (track_id, version, sound) SELECT id, ?2, ?3 FROM tracks WHERE id = ?1",
        params![id, sound.version, sound.sound],
    )?;
    Ok(())
}

/// The number changes with the way [`audio::fingerprint`] works.
pub(crate) fn listen(path: &Path) -> Result<String> {
    let sound = tags::file_type(path)
        .and_then(|kind| audio::fingerprint(BufReader::new(File::open(path)?), kind))
        .map(|hash| format!("sound1-{}", hash.to_hex()));
    // Damaged files and unusual layouts only match exact copies.
    sound.or_else(|_| {
        let mut whole = blake3::Hasher::new();
        whole.update_reader(File::open(path)?)?;
        Ok(format!("file-{}", whole.finalize().to_hex()))
    })
}
