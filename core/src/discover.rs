//! Finding music without a list of all songs: by folder, by what was played last, and by one
//! search over songs, albums, artists, folders and playlists.

use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};

use rusqlite::OptionalExtension;

use crate::folder::NaturalOrder;
use crate::text::{fold, sort_key};
use crate::{Album, Artist, Library, Playlist, Result};

/// The device that holds the file of a song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Here,
    /// The paired computer. Only on a phone.
    Computer,
}

/// A folder with songs in it, at any depth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongFolder {
    pub place: Place,
    /// Names from the library folder on, with `/` between them. The folder's identity.
    pub path: String,
    /// The last name in `path`.
    pub name: String,
    /// Folders right inside it.
    pub folder_count: usize,
    /// All songs in it, also those in folders inside.
    pub track_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SongsInFolder {
    pub folders: Vec<SongFolder>,
    /// Songs right inside, in the order in which file managers list them.
    pub track_ids: Vec<i64>,
}

/// Something that was played from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recent {
    Album(Album),
    /// Where a song without an album is.
    Folder(SongFolder),
}

/// What a search finds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    /// See [`Library::search`].
    pub track_ids: Vec<i64>,
    /// These four have a name in which every word that was typed starts a word.
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub folders: Vec<SongFolder>,
    pub playlists: Vec<Playlist>,
}

/// The library folders, to tell which part of a path means something to the user.
pub(crate) struct Roots(Vec<PathBuf>);

impl Roots {
    pub fn new(mut folders: Vec<String>) -> Self {
        // Inside another library folder, the outer one counts.
        folders.sort_by_key(String::len);
        Self(folders.into_iter().map(PathBuf::from).collect())
    }

    /// The path of a file from its library folder on, with `/` between the names.
    pub fn shown(&self, path: &str) -> String {
        let file = Path::new(path);
        if let Some((root, inside)) = self.0.iter().find_map(|r| Some((r, file.strip_prefix(r).ok()?))) {
            // A whole drive has no name but its letter.
            let name = match root.file_name() {
                Some(name) => name.to_string_lossy().into_owned(),
                None => root.to_string_lossy().trim_end_matches(['/', '\\']).to_owned(),
            };
            return join(std::iter::once(name).chain(names(inside)));
        }
        // Android has no library folders, but its storage always is in the same places.
        let names: Vec<String> = names(file).collect();
        match names.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["storage", "emulated", _, ref inside @ ..] => inside.join("/"),
            ["storage", _, ref inside @ ..] => format!("SD card/{}", inside.join("/")),
            _ => names.join("/"),
        }
    }
}

fn names(path: &Path) -> impl Iterator<Item = String> {
    path.components().filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
        _ => None,
    })
}

fn join(names: impl Iterator<Item = String>) -> String {
    names.filter(|name| !name.is_empty()).collect::<Vec<_>>().join("/")
}

struct File {
    track: i64,
    place: Place,
    path: String,
}

impl File {
    fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(folder, _)| folder)
    }
}

/// What is left of `path` below `folder`. Everything is below the empty path.
fn below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() { Some(path) } else { path.strip_prefix(folder)?.strip_prefix('/') }
}

impl Library {
    /// The folders at the top of a device. A single one that only holds other folders is skipped.
    pub fn top_folders(&self, place: Place) -> Result<SongsInFolder> {
        let files = self.files()?;
        let mut top = inside(&files, place, "");
        if let [only] = &top.folders[..]
            && top.track_ids.is_empty()
            && only.folder_count > 0
        {
            top = inside(&files, place, &only.path);
        }
        Ok(top)
    }

    /// What is in the folder with this [`SongFolder::path`]. Empty if it is gone.
    pub fn songs_in_folder(&self, place: Place, path: &str) -> Result<SongsInFolder> {
        Ok(inside(&self.files()?, place, path))
    }

    /// All songs of a folder and the folders inside it, folder by folder.
    pub fn all_songs_in_folder(&self, place: Place, path: &str) -> Result<Vec<i64>> {
        let mut files = self.files()?;
        files.retain(|file| file.place == place && below(&file.path, path).is_some());
        files.sort_by_cached_key(|file| (in_order(file.folder()), in_order(&file.path)));
        Ok(files.into_iter().map(|file| file.track).collect())
    }

    /// The folder that a song is in. The one on this device if both have the song.
    pub fn folder_of(&self, track: i64) -> Result<Option<SongFolder>> {
        let files = self.files()?;
        let file = files.iter().find(|file| file.track == track);
        Ok(file.filter(|file| !file.folder().is_empty()).map(|f| folder(&files, f.place, f.folder())))
    }

    /// The name of the folder in which the desktop has a track. Fast enough for every row of a list.
    pub fn folder_on_desktop(&self, track: i64) -> Result<Option<String>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached("SELECT file FROM remote_tracks WHERE track_id = ?1")?;
        let file: Option<String> = stmt.query_row([track], |r| r.get(0)).optional()?.flatten();
        Ok(file.and_then(|file| Some(file.rsplit('/').nth(1)?.to_owned())))
    }

    /// Albums that were played last, newest first. For songs without an album, their folder.
    pub fn recently_played(&self, limit: usize) -> Result<Vec<Recent>> {
        let played = self.ids(
            "SELECT s.track_id FROM track_stats s JOIN tracks t ON t.id = s.track_id
             WHERE s.last_played_at IS NOT NULL AND NOT t.missing
             ORDER BY s.last_played_at DESC LIMIT 500",
            [],
        )?;
        if played.is_empty() {
            return Ok(Vec::new());
        }
        let (albums, files) = (self.albums()?, self.files()?);
        let mut seen_albums = HashSet::new();
        let mut seen_folders = HashSet::new();
        let mut recent = Vec::new();
        for track in played {
            if recent.len() == limit {
                break;
            }
            if let Some(at) = albums.iter().position(|album| album.track_ids.contains(&track)) {
                if seen_albums.insert(at) {
                    recent.push(Recent::Album(albums[at].clone()));
                }
            } else if let Some(file) = files.iter().find(|file| file.track == track)
                && !file.folder().is_empty()
                && seen_folders.insert((file.place, file.folder()))
            {
                recent.push(Recent::Folder(folder(&files, file.place, file.folder())));
            }
        }
        Ok(recent)
    }

    /// Songs that were played last, newest first, with when that was in milliseconds since 1970.
    pub fn recent_songs(&self, limit: usize) -> Result<Vec<(i64, i64)>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT s.track_id, s.last_played_at FROM track_stats s JOIN tracks t ON t.id = s.track_id
             WHERE s.last_played_at IS NOT NULL AND NOT t.missing
             ORDER BY s.last_played_at DESC LIMIT ?1",
        )?;
        let songs = stmt.query_map([limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(songs.collect::<rusqlite::Result<_>>()?)
    }

    /// Searches songs and everything they are grouped by. An empty search finds nothing.
    pub fn find(&self, text: &str) -> Result<Found> {
        let typed = words(text);
        if typed.is_empty() {
            return Ok(Found::default());
        }
        let matches = |name: &str| {
            let name = words(name);
            typed.iter().all(|typed| name.iter().any(|word| word.starts_with(typed.as_str())))
        };
        let mut found = Found {
            track_ids: self.search(text)?,
            albums: self.albums()?,
            artists: self.artists()?,
            folders: Vec::new(),
            playlists: self.playlists()?,
        };
        found.albums.retain(|album| matches(&album.title));
        found.artists.retain(|artist| matches(&artist.name));
        found.playlists.retain(|playlist| matches(&playlist.name));

        let files = self.files()?;
        let mut seen = HashSet::new();
        for file in &files {
            let mut path = file.folder();
            // A folder that was seen had the ones around it seen too.
            while !path.is_empty() && seen.insert((file.place, path)) {
                let (around, name) = path.rsplit_once('/').unwrap_or(("", path));
                if matches(name) {
                    found.folders.push(folder(&files, file.place, path));
                }
                path = around;
            }
        }
        found.folders.sort_by_cached_key(|folder| (sort_key(&folder.name), folder.path.clone()));
        Ok(found)
    }

    /// Where every song is. A song that is on both devices is there twice, first the one here.
    fn files(&self) -> Result<Vec<File>> {
        let roots = Roots::new(self.folders()?);
        let conn = self.reader();
        let mut stmt = conn.prepare_cached(
            "SELECT t.id, iif(r.track_id IS NULL OR r.own_duration_ms IS NOT NULL, t.path, NULL),
                    iif(r.gone, NULL, r.file)
             FROM tracks t LEFT JOIN remote_tracks r ON r.track_id = t.id WHERE NOT t.missing",
        )?;
        let mut rows = stmt.query([])?;
        let mut files = Vec::new();
        while let Some(row) = rows.next()? {
            let track = row.get(0)?;
            if let Some(path) = row.get::<_, Option<String>>(1)? {
                files.push(File { track, place: Place::Here, path: roots.shown(&path) });
            }
            if let Some(path) = row.get(2)? {
                files.push(File { track, place: Place::Computer, path });
            }
        }
        Ok(files)
    }
}

fn words(text: &str) -> Vec<String> {
    let text = fold(text);
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

fn in_order(name: &str) -> (NaturalOrder, String) {
    (NaturalOrder(fold(name)), name.to_owned())
}

fn folder(files: &[File], place: Place, path: &str) -> SongFolder {
    let mut folders = HashSet::new();
    let mut track_count = 0;
    for file in files.iter().filter(|file| file.place == place) {
        let Some(rest) = below(&file.path, path) else { continue };
        track_count += 1;
        folders.extend(rest.split_once('/').map(|(name, _)| name));
    }
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name).to_owned();
    SongFolder { place, path: path.to_owned(), name, folder_count: folders.len(), track_count }
}

fn inside(files: &[File], place: Place, path: &str) -> SongsInFolder {
    // For each folder, the names of those in it and the number of songs.
    let mut folders = BTreeMap::<&str, (HashSet<&str>, usize)>::new();
    let mut songs = Vec::new();
    for file in files.iter().filter(|file| file.place == place) {
        let Some(rest) = below(&file.path, path) else { continue };
        match rest.split_once('/') {
            Some((name, rest)) => {
                let (inner, count) = folders.entry(name).or_default();
                inner.extend(rest.split_once('/').map(|(name, _)| name));
                *count += 1;
            }
            None => songs.push((in_order(rest), file.track)),
        }
    }
    let mut folders: Vec<SongFolder> = folders
        .into_iter()
        .map(|(name, (inner, track_count))| SongFolder {
            place,
            path: if path.is_empty() { name.to_owned() } else { format!("{path}/{name}") },
            name: name.to_owned(),
            folder_count: inner.len(),
            track_count,
        })
        .collect();
    folders.sort_by_cached_key(|folder| in_order(&folder.name));
    songs.sort();
    SongsInFolder { folders, track_ids: songs.into_iter().map(|(_, track)| track).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_library_folder_and_what_is_in_it_is_shown() {
        let roots = Roots::new(vec!["/home/me/Music/Rock".into(), "/home/me/Music".into(), "/mnt".into()]);
        assert_eq!(roots.shown("/home/me/Music/Rock/a.mp3"), "Music/Rock/a.mp3");
        assert_eq!(roots.shown("/mnt/a.mp3"), "mnt/a.mp3");
        assert_eq!(roots.shown("/storage/emulated/0/Download/a.mp3"), "Download/a.mp3");
        assert_eq!(roots.shown("/storage/12AB-34CD/Music/a.mp3"), "SD card/Music/a.mp3");
    }

    #[cfg(windows)]
    #[test]
    fn a_whole_drive_is_named_by_its_letter() {
        assert_eq!(Roots::new(vec![r"E:\".into()]).shown(r"E:\Trips\a.mp3"), "E:/Trips/a.mp3");
    }
}
