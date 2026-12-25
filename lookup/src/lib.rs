//! Finds what is missing in the tags of a song in free online databases: song info in MusicBrainz,
//! covers in the Cover Art Archive, lyrics in LRCLIB.
//!
//! Nothing here runs unless the user has turned it on, and nothing here changes a song. What was
//! found goes to the library and waits there until the user has seen it. `docs/online-info.md` says
//! what is sent, to whom, and under which rules.

mod compare;
mod covers;
mod finder;
mod guess;
mod lyrics;
mod musicbrainz;
mod web;

use std::time::Duration;

use music_core::{InfoFill, MissingInfo};

pub use finder::{Finder, Progress, Trouble};
pub use web::{Error, Internet, Result, Web};

/// What is known about a song before anybody is asked. Empty text where there is no tag.
#[derive(Debug, Clone, Default)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Without the extension.
    pub file_name: String,
    /// The folder of the file and the one around it, below the library folder. These often carry the
    /// names of the album and the artist.
    pub folders: Vec<String>,
    pub duration: Duration,
}

/// What was found for a song, and the picture that belongs to it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// Only what the song does not have.
    pub fill: InfoFill,
    pub cover: Option<Vec<u8>>,
}

/// The services, and what they have told so far that helps with the next song.
pub struct Services {
    web: Box<dyn Web>,
    artists: musicbrainz::KnownArtists,
}

impl Services {
    pub fn new(web: Box<dyn Web>) -> Self {
        Self { web, artists: Default::default() }
    }

    /// Looks for what is `missing` in a song. `None` if there is nothing that could be this song.
    pub fn look_up(&self, song: &Song, missing: &MissingInfo) -> Result<Option<Found>> {
        let web = &*self.web;
        let guesses = guess::guesses(song);
        let info = missing.title
            || missing.artist
            || missing.album
            || missing.album_artist
            || missing.year
            || missing.track_no
            || missing.cover;
        let recording = if info { musicbrainz::find(web, &self.artists, song, &guesses)? } else { None };

        let mut found = Found { fill: InfoFill { sure: true, ..InfoFill::default() }, cover: None };
        let fill = &mut found.fill;
        if let Some(recording) = &recording {
            fill.sure = recording.sure;
            fill.title = missing.title.then(|| recording.title.clone());
            fill.artist = missing.artist.then(|| recording.artist.clone());
            fill.year = missing.year.then_some(recording.year).flatten();
            if let Some(release) = &recording.release {
                fill.album = missing.album.then(|| release.title.clone());
                fill.album_artist = missing.album_artist.then(|| release.artist.clone());
                // A track number without its disc is misleading, and so is a disc on an album with one.
                if missing.track_no {
                    fill.track_no = release.track_no;
                    fill.disc_no = release.disc_no;
                }
                if missing.cover {
                    found.cover = covers::front(web, &release.group)?;
                }
            }
        }
        if missing.lyrics {
            // Under the name that the song has now, or else the one that was just found.
            let (title, artist, sure) = match &recording {
                Some(r) => (r.title.as_str(), r.artist.as_str(), r.sure),
                None if !song.title.is_empty() && !song.artist.is_empty() => {
                    (song.title.as_str(), song.artist.as_str(), true)
                }
                None => match guesses.iter().find(|g| !g.artist.is_empty()) {
                    Some(guess) => (guess.title.as_str(), guess.artist.as_str(), false),
                    None => ("", "", false),
                },
            };
            if !title.is_empty()
                && let Some(lyrics) = lyrics::find(web, title, artist, song.duration)?
            {
                found.fill.lyrics = Some(lyrics);
                found.fill.sure &= sure;
            }
        }
        let nothing = found.cover.is_none() && found.fill.is_empty();
        Ok((!nothing).then_some(found))
    }
}
