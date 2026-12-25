use anyhow::Result;

use super::library::MusicLibrary;

/// What the edited songs have in common. A missing value means that they differ. Empty text, 0
/// and an empty picture mean that no song has the tag.
pub struct TagSheet {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub lyrics: Option<String>,
    pub cover: Option<Vec<u8>>,
}

/// Changes to the tags of a song. A missing value leaves the tag as it is. Empty text, 0 and an
/// empty picture remove it.
pub struct TagChanges {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub lyrics: Option<String>,
    pub cover: Option<Vec<u8>>,
}

pub struct SongLyrics {
    pub lines: Vec<String>,
    /// When each line starts. Empty when the lyrics are not synced.
    pub times_ms: Vec<i64>,
    /// From an `.lrc` file next to the song, not from the song itself.
    pub from_file: bool,
}

impl MusicLibrary {
    /// Reads the tags from the files.
    pub fn read_tags(&self, tracks: Vec<i64>) -> Result<TagSheet> {
        let t = self.library.common_tags(&tracks)?;
        Ok(TagSheet {
            title: t.title,
            artist: t.artist,
            album: t.album,
            album_artist: t.album_artist,
            genre: t.genre,
            year: t.year,
            track_no: t.track_no,
            disc_no: t.disc_no,
            lyrics: t.lyrics,
            cover: t.cover,
        })
    }

    /// Asks the paired computer if the song is only there, which can take seconds.
    pub fn lyrics(&self, track: i64) -> Result<Option<SongLyrics>> {
        Ok(super::sync::lyrics(&self.library, track)?.map(|lyrics| SongLyrics {
            times_ms: lyrics.lines.iter().filter_map(|line| line.time_ms).collect(),
            lines: lyrics.lines.into_iter().map(|line| line.text).collect(),
            from_file: lyrics.source == music_core::LyricsSource::LrcFile,
        }))
    }
}

impl TagChanges {
    pub(crate) fn into_core(self) -> music_core::TagEdit {
        music_core::TagEdit {
            title: self.title,
            artist: self.artist,
            album: self.album,
            album_artist: self.album_artist,
            genre: self.genre,
            year: self.year,
            track_no: self.track_no,
            disc_no: self.disc_no,
            lyrics: self.lyrics,
            cover: self.cover,
        }
    }
}
