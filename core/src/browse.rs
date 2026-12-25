//! Albums and artists. Both are worked out from the tags of the tracks and stored nowhere, so
//! they can never disagree with the files.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::text::sort_key;
use crate::{Library, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    pub title: String,
    /// `None` for a compilation of several artists.
    pub artist: Option<String>,
    pub year: Option<i64>,
    pub art_key: Option<String>,
    /// In the order of the album.
    pub track_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artist {
    pub name: String,
    pub album_count: usize,
    pub art_key: Option<String>,
    /// By album, then in the order of the album.
    pub track_ids: Vec<i64>,
}

struct Entry {
    id: i64,
    folder: PathBuf,
    album: String,
    album_sort: String,
    artist: String,
    year: Option<i64>,
    art_key: Option<String>,
}

#[derive(PartialEq, Eq, Hash)]
enum AlbumKey {
    /// Title and artist. The same album in two folders, such as one per disc, is one album.
    Artist(String, String),
    /// Title and folder of a compilation.
    Compilation(String, PathBuf),
}

impl Library {
    /// All albums by title. Tracks without an album are left out.
    pub fn albums(&self) -> Result<Vec<Album>> {
        let tracks = self.entries()?;
        let compilations = compilations(&tracks);
        let mut albums = Vec::<Album>::new();
        let mut index = HashMap::<AlbumKey, usize>::new();
        for track in tracks {
            if track.album.is_empty() {
                continue;
            }
            let compilation = compilations.contains(&track.folder);
            let key = match compilation {
                true => AlbumKey::Compilation(track.album_sort, track.folder),
                false => AlbumKey::Artist(track.album_sort, sort_key(&track.artist)),
            };
            let at = *index.entry(key).or_insert_with(|| {
                albums.push(Album {
                    title: track.album,
                    artist: (!compilation).then_some(track.artist),
                    year: None,
                    art_key: None,
                    track_ids: Vec::new(),
                });
                albums.len() - 1
            });
            let album = &mut albums[at];
            album.year = album.year.or(track.year);
            album.art_key = album.art_key.take().or(track.art_key);
            album.track_ids.push(track.id);
        }
        Ok(albums)
    }

    /// All artists by name. An artist is who the album is by, so guests on single tracks do not
    /// fill the list. Tracks without an artist are left out.
    pub fn artists(&self) -> Result<Vec<Artist>> {
        let mut artists = HashMap::<String, (Artist, String)>::new();
        for track in self.entries()? {
            if track.artist.is_empty() {
                continue;
            }
            let (artist, last_album) = artists.entry(sort_key(&track.artist)).or_insert_with(|| {
                let artist =
                    Artist { name: track.artist, album_count: 0, art_key: None, track_ids: Vec::new() };
                (artist, String::new())
            });
            // The tracks come sorted by album.
            if !track.album.is_empty() && *last_album != track.album_sort {
                artist.album_count += 1;
                *last_album = track.album_sort;
            }
            artist.art_key = artist.art_key.take().or(track.art_key);
            artist.track_ids.push(track.id);
        }
        let mut artists: Vec<_> = artists.into_iter().collect();
        artists.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Ok(artists.into_iter().map(|(_, (artist, _))| artist).collect())
    }

    /// Every track, by album and then in the order of the album.
    fn entries(&self) -> Result<Vec<Entry>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT id, path, album, album_sort, album_artist, year, art_key FROM tracks
             WHERE missing = 0 ORDER BY album_sort, disc_no, track_no, title_sort, id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Entry {
                id: row.get(0)?,
                folder: Path::new(row.get_ref(1)?.as_str()?).parent().unwrap_or(Path::new("")).to_owned(),
                album: row.get(2)?,
                album_sort: row.get(3)?,
                artist: row.get(4)?,
                year: row.get(5)?,
                art_key: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// Folders that hold one album by several artists. Such files often lack the tag that says so,
/// and would fall apart into one album per artist. A folder with more than one album proves
/// nothing: two artists in it can each have their own "Greatest Hits".
fn compilations(tracks: &[Entry]) -> HashSet<PathBuf> {
    struct Folder<'a> {
        album: &'a str,
        artist: &'a str,
        one_album: bool,
        one_artist: bool,
    }
    let mut folders = HashMap::<&Path, Folder>::new();
    for track in tracks {
        let folder = folders.entry(&track.folder).or_insert(Folder {
            album: &track.album_sort,
            artist: &track.artist,
            one_album: true,
            one_artist: true,
        });
        folder.one_album &= folder.album == track.album_sort;
        folder.one_artist &= sort_key(folder.artist) == sort_key(&track.artist);
    }
    folders
        .into_iter()
        .filter(|(_, folder)| folder.one_album && !folder.one_artist)
        .map(|(path, _)| path.to_owned())
        .collect()
}
