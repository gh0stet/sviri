//! Song info that was found online: what is missing in a song, what was found for it, and what was
//! written into it. The searching itself is in `music_lookup`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{Error, Library, Result, SongTags, TagEdit, Track, now_ms, tags};

/// A song for which nothing was found is looked up again after this time. The databases grow.
const ASK_AGAIN_MS: i64 = 180 * 24 * 60 * 60 * 1000;

/// What the user wants to have looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wanted {
    /// Title, artist, album, year, track number and cover.
    pub info: bool,
    pub lyrics: bool,
}

impl Wanted {
    fn bits(self) -> i64 {
        i64::from(self.info) | i64::from(self.lyrics) << 1
    }
}

/// The tags that a song does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MissingInfo {
    pub title: bool,
    pub artist: bool,
    pub album: bool,
    pub album_artist: bool,
    pub year: bool,
    pub track_no: bool,
    pub cover: bool,
    pub lyrics: bool,
}

/// A song that is to be looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub track: Track,
    /// As they are in the file. The title of a [`Track`] can be the name of the file.
    pub tags: SongTags,
    pub missing: MissingInfo,
    /// The folder of the file and the one around it, without those above the library folder.
    pub folders: Vec<String>,
}

/// Tags to add to a song. `None` where the song has one, or where none was found.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InfoFill {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_no: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disc_no: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lyrics: Option<String>,
    /// Hash of the picture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    /// Everything fits, so that it is most likely this song.
    pub sure: bool,
}

impl InfoFill {
    pub fn is_empty(&self) -> bool {
        *self == Self { sure: self.sure, ..Self::default() }
    }

    /// Drops what `keep` does not agree with.
    fn retain(&mut self, keep: MissingInfo) {
        fn only<T>(value: &mut Option<T>, keep: bool) {
            if !keep {
                *value = None;
            }
        }
        only(&mut self.title, keep.title);
        only(&mut self.artist, keep.artist);
        only(&mut self.album, keep.album);
        only(&mut self.album_artist, keep.album_artist);
        only(&mut self.year, keep.year);
        only(&mut self.track_no, keep.track_no);
        only(&mut self.disc_no, keep.track_no);
        only(&mut self.cover, keep.cover);
        only(&mut self.lyrics, keep.lyrics);
    }

    /// Both together. Where both have something, `other` counts.
    fn and(self, other: Self) -> Self {
        Self {
            title: other.title.or(self.title),
            artist: other.artist.or(self.artist),
            album: other.album.or(self.album),
            album_artist: other.album_artist.or(self.album_artist),
            year: other.year.or(self.year),
            track_no: other.track_no.or(self.track_no),
            disc_no: other.disc_no.or(self.disc_no),
            lyrics: other.lyrics.or(self.lyrics),
            cover: other.cover.or(self.cover),
            sure: other.sure,
        }
    }
}

/// What was found for a song, or written into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundInfo {
    pub track: i64,
    pub fill: InfoFill,
}

impl Library {
    /// What is missing in a song, or `None` if it has everything that is `wanted`. Reads the file.
    pub fn missing_info(&self, id: i64, wanted: Wanted) -> Result<Option<Lookup>> {
        let track = self.tracks(&[id])?.pop().ok_or(Error::NotFound)?;
        let tags = self.song_tags(id)?;
        let missing = self.missing(&track, &tags, wanted)?;
        if missing == MissingInfo::default() {
            return Ok(None);
        }
        let folders = self.folder_names(Path::new(&track.path))?;
        Ok(Some(Lookup { track, tags, missing, folders }))
    }

    fn missing(&self, track: &Track, tags: &SongTags, wanted: Wanted) -> Result<MissingInfo> {
        let info = wanted.info;
        Ok(MissingInfo {
            title: info && tags.title.is_empty(),
            artist: info && tags.artist.is_empty(),
            album: info && tags.album.is_empty(),
            // Only together with the album. Alone, it is hardly ever missed.
            album_artist: info && tags.album.is_empty() && tags.album_artist.is_empty(),
            year: info && tags.year.is_none(),
            track_no: info && tags.track_no.is_none() && tags.disc_no.is_none(),
            // A picture next to the song will do as well.
            cover: info && tags.cover.is_none() && track.art_key.is_none(),
            lyrics: wanted.lyrics && tags.lyrics.is_empty() && self.lyrics(track.id)?.is_none(),
        })
    }

    fn folder_names(&self, song: &Path) -> Result<Vec<String>> {
        let roots = self.folders()?;
        let folders = song.ancestors().skip(1).take(2);
        // The library folder itself has a name like "Music".
        let below = folders.take_while(|folder| !roots.iter().any(|root| Path::new(root) == *folder));
        Ok(below.filter_map(|f| Some(f.file_name()?.to_string_lossy().into_owned())).collect())
    }

    /// The next song of the library that nobody has looked up yet, after the one with id `after`.
    /// Leaves out what is not on this device.
    pub fn next_to_look_up(&self, wanted: Wanted, after: i64) -> Result<Option<i64>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT t.id FROM tracks t LEFT JOIN lookups l ON l.track_id = t.id
             WHERE t.id > ?1 AND t.missing = 0 AND t.path NOT LIKE 'remote:%'
               AND (l.track_id IS NULL OR l.asked & ?2 != ?2
                    OR (l.found IS NULL AND l.filled IS NULL AND l.asked & 4 = 0 AND l.asked_at < ?3))
             ORDER BY t.id LIMIT 1",
        )?;
        let again = now_ms() - ASK_AGAIN_MS;
        Ok(stmt.query_row(params![after, wanted.bits(), again], |r| r.get(0)).optional()?)
    }

    /// How many songs [`Library::next_to_look_up`] still has for the first time.
    pub fn left_to_look_up(&self, wanted: Wanted) -> Result<u32> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT count(*) FROM tracks t LEFT JOIN lookups l ON l.track_id = t.id
             WHERE t.missing = 0 AND t.path NOT LIKE 'remote:%'
               AND (l.track_id IS NULL OR l.asked & ?1 != ?1)",
        )?;
        Ok(stmt.query_row([wanted.bits()], |r| r.get(0))?)
    }

    /// Remembers what came out of a search, also if that was nothing. The info waits for the user,
    /// and the song stays as it is.
    pub fn save_lookup(
        &self,
        id: i64,
        wanted: Wanted,
        found: Option<(InfoFill, Option<Vec<u8>>)>,
    ) -> Result<()> {
        let json = match found {
            Some((mut fill, cover)) => {
                fill.cover = cover.map(|picture| self.keep_cover(&picture)).transpose()?;
                Some(serde_json::to_string(&fill).expect("plain data"))
            }
            None => None,
        };
        // The track may have been deleted since.
        self.writer().execute(
            "INSERT INTO lookups (track_id, asked, asked_at, found)
             SELECT id, ?2, ?3, ?4 FROM tracks WHERE id = ?1
             ON CONFLICT (track_id) DO UPDATE SET
                 asked = asked | excluded.asked, asked_at = excluded.asked_at, found = excluded.found",
            params![id, wanted.bits(), now_ms(), json],
        )?;
        Ok(())
    }

    fn keep_cover(&self, picture: &[u8]) -> Result<String> {
        let key = blake3::hash(picture).to_hex()[..32].to_owned();
        let path = self.found_cover_path(&key);
        if !path.exists() {
            std::fs::create_dir_all(&self.found_covers)?;
            let temp = path.with_extension("tmp");
            std::fs::write(&temp, picture)?;
            std::fs::rename(&temp, &path)?;
        }
        Ok(key)
    }

    /// The picture of an [`InfoFill::cover`] that waits for the user.
    pub fn found_cover_path(&self, key: &str) -> PathBuf {
        self.found_covers.join(key)
    }

    /// Everything that was found and waits for the user, by album.
    pub fn found_info(&self) -> Result<Vec<FoundInfo>> {
        self.lookups(
            "SELECT track_id, found FROM lookups JOIN tracks t ON t.id = track_id
             WHERE found IS NOT NULL AND t.missing = 0 ORDER BY t.path",
        )
    }

    /// Everything that was written into songs, the latest first.
    pub fn filled_info(&self) -> Result<Vec<FoundInfo>> {
        self.lookups(
            "SELECT track_id, filled FROM lookups JOIN tracks t ON t.id = track_id
             WHERE filled IS NOT NULL AND t.missing = 0 ORDER BY filled_at DESC, t.path",
        )
    }

    fn lookups(&self, sql: &str) -> Result<Vec<FoundInfo>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        let read = |row: rusqlite::Result<(i64, String)>| {
            row.map(|(track, json)| Some(FoundInfo { track, fill: serde_json::from_str(&json).ok()? }))
        };
        Ok(rows.filter_map(|row| read(row).transpose()).collect::<rusqlite::Result<_>>()?)
    }

    fn lookup(&self, id: i64) -> Result<(Option<InfoFill>, Option<InfoFill>)> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached("SELECT found, filled FROM lookups WHERE track_id = ?1")?;
        let row: Option<(Option<String>, Option<String>)> =
            stmt.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let read = |json: Option<String>| json.and_then(|json| serde_json::from_str(&json).ok());
        Ok(row.map_or((None, None), |(found, filled)| (read(found), read(filled))))
    }

    /// The edit that puts what was found into the song. Reads the song again and leaves out every
    /// tag that it has by now. `None` if nothing is left.
    ///
    /// After the edit, call [`Library::end_fill`]. What is about to be written is remembered before,
    /// so that it can be undone even if the app is stopped in between.
    pub fn begin_fill(&self, id: i64) -> Result<Option<TagEdit>> {
        let (Some(mut fill), filled) = self.lookup(id)? else { return Ok(None) };
        let track = self.tracks(&[id])?.pop().ok_or(Error::NotFound)?;
        let all = Wanted { info: true, lyrics: true };
        fill.retain(self.missing(&track, &self.song_tags(id)?, all)?);
        let cover = fill.cover.as_ref().map(|key| std::fs::read(self.found_cover_path(key)));
        // A cover that has gone missing is no reason to leave out the rest.
        let cover = cover.and_then(|picture| picture.ok());
        if cover.is_none() {
            fill.cover = None;
        }
        if fill.is_empty() {
            self.dismiss_found(&[id])?;
            return Ok(None);
        }
        self.write_filled(id, Some(&filled.unwrap_or_default().and(fill.clone())))?;
        Ok(Some(TagEdit {
            title: fill.title,
            artist: fill.artist,
            album: fill.album,
            album_artist: fill.album_artist,
            genre: None,
            year: fill.year,
            track_no: fill.track_no,
            disc_no: fill.disc_no,
            lyrics: fill.lyrics,
            cover,
        }))
    }

    /// Says whether the edit of [`Library::begin_fill`] went well. If not, the info goes on waiting.
    pub fn end_fill(&self, id: i64, written: bool) -> Result<()> {
        if written {
            self.writer().execute("UPDATE lookups SET found = NULL WHERE track_id = ?1", [id])?;
            return Ok(());
        }
        // What had been written by an earlier fill is still in the song.
        let Some(filled) = self.lookup(id)?.1 else { return Ok(()) };
        let still = self.still_there(id, filled)?;
        self.write_filled(id, (!still.is_empty()).then_some(&still))
    }

    /// The edit that takes what was filled in out of the song again. Leaves alone what the user has
    /// changed since. After it, call [`Library::end_undo_fill`].
    pub fn undo_fill(&self, id: i64) -> Result<TagEdit> {
        let filled = self.lookup(id)?.1.ok_or(Error::NotFound)?;
        let fill = self.still_there(id, filled)?;
        let gone = |text: Option<String>| text.map(|_| String::new());
        Ok(TagEdit {
            title: gone(fill.title),
            artist: gone(fill.artist),
            album: gone(fill.album),
            album_artist: gone(fill.album_artist),
            genre: None,
            year: fill.year.map(|_| 0),
            track_no: fill.track_no.map(|_| 0),
            disc_no: fill.disc_no.map(|_| 0),
            lyrics: gone(fill.lyrics),
            cover: fill.cover.map(|_| Vec::new()),
        })
    }

    pub fn end_undo_fill(&self, id: i64) -> Result<()> {
        self.write_filled(id, None)
    }

    /// The part of `filled` that the song still has.
    fn still_there(&self, id: i64, mut filled: InfoFill) -> Result<InfoFill> {
        let tags = self.song_tags(id)?;
        // The way they were written, see `SongTags::with`.
        let as_written = SongTags::default().with(&TagEdit {
            title: filled.title.clone(),
            artist: filled.artist.clone(),
            album: filled.album.clone(),
            album_artist: filled.album_artist.clone(),
            lyrics: filled.lyrics.clone(),
            ..TagEdit::default()
        })?;
        let cover = tags.cover.as_deref().map(|c| blake3::hash(c).to_hex()[..32].to_owned());
        filled.retain(MissingInfo {
            title: tags.title == as_written.title,
            artist: tags.artist == as_written.artist,
            album: tags.album == as_written.album,
            album_artist: tags.album_artist == as_written.album_artist,
            year: tags.year == filled.year,
            track_no: tags.track_no == filled.track_no && tags.disc_no == filled.disc_no,
            cover: cover == filled.cover,
            lyrics: tags.lyrics == as_written.lyrics,
        });
        Ok(filled)
    }

    fn write_filled(&self, id: i64, filled: Option<&InfoFill>) -> Result<()> {
        let json = filled.map(|f| serde_json::to_string(f).expect("plain data"));
        self.writer().execute(
            "UPDATE lookups SET filled = ?2, filled_at = iif(?2 IS NULL, NULL, ?3) WHERE track_id = ?1",
            params![id, json, now_ms()],
        )?;
        Ok(())
    }

    /// Forgets what was found for these songs, because the user does not want it. They are not looked
    /// up again by themselves.
    pub fn dismiss_found(&self, ids: &[i64]) -> Result<()> {
        let mut conn = self.writer();
        let tx = conn.transaction()?;
        for id in ids {
            tx.prepare_cached("UPDATE lookups SET found = NULL, asked = asked | 4 WHERE track_id = ?1")?
                .execute([id])?;
        }
        Ok(tx.commit()?)
    }

    /// Deletes the covers that nothing waits for any more. Must not run at the same time as
    /// [`Library::save_lookup`].
    pub fn drop_unused_covers(&self) -> Result<()> {
        let Ok(files) = std::fs::read_dir(&self.found_covers) else { return Ok(()) };
        let used: HashSet<String> =
            self.found_info()?.into_iter().filter_map(|found| found.fill.cover).collect();
        for file in files.flatten() {
            if !used.contains(file.file_name().to_string_lossy().as_ref()) {
                let _ = std::fs::remove_file(file.path());
            }
        }
        Ok(())
    }
}

impl Lookup {
    pub fn file_name(&self) -> String {
        tags::file_stem(Path::new(&self.track.path))
    }
}
