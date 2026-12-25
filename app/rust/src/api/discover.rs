//! Folders, what was played last, and the search over everything. See `core/src/discover.rs`.

use anyhow::Result;

use super::library::{Album, Artist, MusicLibrary, album, artist};
use super::playlists::Playlist;

/// A folder with songs in it, at any depth.
pub struct SongFolder {
    /// On the paired computer, and not on this device.
    pub on_computer: bool,
    /// Identifies the folder on its device. For looking up, not for showing.
    pub path: String,
    pub name: String,
    /// Folders right inside it.
    pub folder_count: u32,
    /// All songs in it, also those in folders inside.
    pub track_count: u32,
}

pub struct SongsInFolder {
    pub folders: Vec<SongFolder>,
    /// Songs right inside, in the order of a file manager.
    pub track_ids: Vec<i64>,
}

/// Has either an album or, for songs without one, a folder.
pub struct Recent {
    pub album: Option<Album>,
    pub folder: Option<SongFolder>,
}

pub struct RecentSong {
    pub track: i64,
    /// Milliseconds since 1970.
    pub played_at: i64,
}

pub struct Found {
    pub track_ids: Vec<i64>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub folders: Vec<SongFolder>,
    pub playlists: Vec<Playlist>,
}

impl MusicLibrary {
    /// The folders at the top of a device.
    pub fn top_folders(&self, on_computer: bool) -> Result<SongsInFolder> {
        Ok(contents(self.library.top_folders(place(on_computer))?))
    }

    /// Empty if the folder is gone.
    pub fn songs_in_folder(&self, on_computer: bool, path: String) -> Result<SongsInFolder> {
        Ok(contents(self.library.songs_in_folder(place(on_computer), &path)?))
    }

    /// All songs of a folder and the folders inside it, folder by folder.
    pub fn all_songs_in_folder(&self, on_computer: bool, path: String) -> Result<Vec<i64>> {
        Ok(self.library.all_songs_in_folder(place(on_computer), &path)?)
    }

    pub fn folder_of(&self, track: i64) -> Result<Option<SongFolder>> {
        Ok(self.library.folder_of(track)?.map(folder))
    }

    /// Newest first.
    pub fn recently_played(&self, limit: u32) -> Result<Vec<Recent>> {
        let recent = self.library.recently_played(limit as usize)?.into_iter().map(|recent| match recent {
            music_core::Recent::Album(a) => Recent { album: Some(album(&self.library, a)), folder: None },
            music_core::Recent::Folder(f) => Recent { album: None, folder: Some(folder(f)) },
        });
        Ok(recent.collect())
    }

    /// Songs that were played last, newest first.
    pub fn recent_songs(&self, limit: u32) -> Result<Vec<RecentSong>> {
        let songs = self.library.recent_songs(limit as usize)?;
        Ok(songs.into_iter().map(|(track, played_at)| RecentSong { track, played_at }).collect())
    }

    /// Searches songs, albums, artists, folders and playlists.
    pub fn find(&self, text: String) -> Result<Found> {
        let found = self.library.find(&text)?;
        Ok(Found {
            track_ids: found.track_ids,
            albums: found.albums.into_iter().map(|a| album(&self.library, a)).collect(),
            artists: found.artists.into_iter().map(|a| artist(&self.library, a)).collect(),
            folders: found.folders.into_iter().map(folder).collect(),
            playlists: found
                .playlists
                .into_iter()
                .map(|p| Playlist { id: p.id, name: p.name, smart: p.smart })
                .collect(),
        })
    }

    /// The cover of a song in its full size, still encoded. Missing if there is none, or if it is
    /// on the paired computer and that does not answer. The library only keeps small ones.
    pub fn picture(&self, track: i64) -> Result<Option<Vec<u8>>> {
        super::sync::picture(&self.library, track)
    }
}

fn place(on_computer: bool) -> music_core::Place {
    if on_computer { music_core::Place::Computer } else { music_core::Place::Here }
}

fn contents(songs: music_core::SongsInFolder) -> SongsInFolder {
    SongsInFolder { folders: songs.folders.into_iter().map(folder).collect(), track_ids: songs.track_ids }
}

fn folder(folder: music_core::SongFolder) -> SongFolder {
    SongFolder {
        on_computer: folder.place == music_core::Place::Computer,
        path: folder.path,
        name: folder.name,
        folder_count: folder.folder_count as u32,
        track_count: folder.track_count as u32,
    }
}
