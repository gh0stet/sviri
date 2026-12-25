use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use flutter_rust_bridge::frb;
use music_core::{InfoFill, Library, TagEdit};
use music_lookup::{Finder, Internet, Progress, Trouble};

use super::library::MusicLibrary;
use super::tags::TagChanges;
use crate::frb_generated::StreamSink;

/// What to look up online.
pub struct WantedInfo {
    /// Title, artist, album, year, track number and cover.
    pub info: bool,
    pub lyrics: bool,
}

/// Info that was found for a song, or that was written into it. Fields that the song has already, or
/// that nobody knows, are missing.
pub struct SongInfo {
    pub track: i64,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<u32>,
    pub track_no: Option<u32>,
    /// The file of the cover, while it waits for the user.
    pub cover: Option<String>,
    pub has_cover: bool,
    pub has_lyrics: bool,
    /// The lyrics follow the song.
    pub synced_lyrics: bool,
    /// Title, artist and length all fit.
    pub sure: bool,
}

pub struct InfoProgress {
    /// Of the songs that the user has chosen.
    pub done: u32,
    pub total: u32,
    pub found: u32,
    /// Why the search has stopped.
    pub trouble: Option<String>,
}

type Listener = Arc<Mutex<Option<StreamSink<InfoProgress>>>>;

/// Finds missing song info online. Asks nobody until it is told to, and changes no songs.
#[frb(opaque)]
pub struct InfoFinder {
    library: Arc<Library>,
    finder: Finder,
    listener: Listener,
}

impl InfoFinder {
    /// `version` is that of the app. The services want to know it. Tests name a `server` that answers
    /// instead of them.
    #[frb(sync)]
    pub fn new(library_: &MusicLibrary, version: String, server: Option<String>) -> Result<InfoFinder> {
        let web = match server {
            Some(server) => Internet::instead(&version, &server),
            None => Internet::new(&version),
        };
        let library = library_.library.clone();
        let listener = Listener::default();
        let changed = listener.clone();
        let finder = Finder::new(library.clone(), Box::new(web), move |progress| {
            if let Some(sink) = &*changed.lock().unwrap_or_else(PoisonError::into_inner) {
                let _ = sink.add(progress.into());
            }
        })?;
        Ok(Self { library, finder, listener })
    }

    /// Sends how far the search is, after every song, also for those of the whole library.
    pub fn progress(&self, sink: StreamSink<InfoProgress>) {
        *self.listener.lock().unwrap_or_else(PoisonError::into_inner) = Some(sink);
    }

    /// Looks these songs up now, also if that was done before.
    #[frb(sync)]
    pub fn look_up(&self, tracks: Vec<i64>, wanted: WantedInfo) {
        self.finder.look_up(&tracks, wanted.into());
    }

    #[frb(sync)]
    pub fn stop(&self) {
        self.finder.stop();
    }

    /// Goes through the whole library in the background, or stops that if nothing is wanted.
    #[frb(sync)]
    pub fn look_through_library(&self, wanted: Option<WantedInfo>) {
        self.finder.look_through_library(wanted.map(Into::into));
    }

    /// How many songs of the library were never looked up.
    pub fn left(&self, wanted: WantedInfo) -> Result<u32> {
        Ok(self.library.left_to_look_up(wanted.into())?)
    }

    /// What was found and waits for the user.
    pub fn found(&self) -> Result<Vec<SongInfo>> {
        let found = self.library.found_info()?;
        Ok(found.into_iter().map(|f| song_info(&self.library, f.track, f.fill)).collect())
    }

    /// What was written into songs, the latest first.
    pub fn filled(&self) -> Result<Vec<SongInfo>> {
        let filled = self.library.filled_info()?;
        let info =
            |f: music_core::FoundInfo| SongInfo { cover: None, ..song_info(&self.library, f.track, f.fill) };
        Ok(filled.into_iter().map(info).collect())
    }

    /// The edit that puts the info into the song. Missing if the song has all of it by now. Say with
    /// [`InfoFinder::end_fill`] how the edit went.
    pub fn begin_fill(&self, track: i64) -> Result<Option<TagChanges>> {
        Ok(self.library.begin_fill(track)?.map(changes))
    }

    pub fn end_fill(&self, track: i64, written: bool) -> Result<()> {
        Ok(self.library.end_fill(track, written)?)
    }

    /// The edit that takes the info out of the song again. After it, call
    /// [`InfoFinder::end_undo`].
    pub fn begin_undo(&self, track: i64) -> Result<TagChanges> {
        Ok(changes(self.library.undo_fill(track)?))
    }

    pub fn end_undo(&self, track: i64) -> Result<()> {
        Ok(self.library.end_undo_fill(track)?)
    }

    /// The user does not want what was found for these songs.
    pub fn dismiss(&self, tracks: Vec<i64>) -> Result<()> {
        Ok(self.library.dismiss_found(&tracks)?)
    }
}

impl From<WantedInfo> for music_core::Wanted {
    fn from(wanted: WantedInfo) -> Self {
        Self { info: wanted.info, lyrics: wanted.lyrics }
    }
}

impl From<Progress> for InfoProgress {
    fn from(progress: Progress) -> Self {
        Self {
            done: progress.done,
            total: progress.total,
            found: progress.found,
            trouble: progress.trouble.map(|trouble| match trouble {
                Trouble::Offline(host) => format!("{host} cannot be reached"),
                Trouble::Busy(host) => format!("{host} has too much to do right now"),
                Trouble::Other(error) => error,
            }),
        }
    }
}

fn song_info(library: &Library, track: i64, fill: InfoFill) -> SongInfo {
    SongInfo {
        track,
        title: fill.title,
        artist: fill.artist,
        album: fill.album,
        year: fill.year,
        track_no: fill.track_no,
        has_cover: fill.cover.is_some(),
        cover: fill.cover.map(|key| library.found_cover_path(&key).to_string_lossy().into_owned()),
        has_lyrics: fill.lyrics.is_some(),
        synced_lyrics: fill.lyrics.is_some_and(|text| text.starts_with('[')),
        sure: fill.sure,
    }
}

fn changes(edit: TagEdit) -> TagChanges {
    TagChanges {
        title: edit.title,
        artist: edit.artist,
        album: edit.album,
        album_artist: edit.album_artist,
        genre: edit.genre,
        year: edit.year,
        track_no: edit.track_no,
        disc_no: edit.disc_no,
        lyrics: edit.lyrics,
        cover: edit.cover,
    }
}
