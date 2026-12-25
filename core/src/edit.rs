use std::fs::{self, File};
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use lofty::file::{FileType, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::ItemKey;

use crate::index::{mtime_ms, store};
use crate::native::{Field, NativeTags, Number};
use crate::{Error, Library, Result, audio, lyrics, native, tags};

/// Between several artists or genres in one text.
const SEPARATOR: &str = "; ";

/// One edit at a time, so that two edits of the same song cannot undo each other.
static EDITING: Mutex<()> = Mutex::new(());

pub(crate) fn one_at_a_time() -> MutexGuard<'static, ()> {
    EDITING.lock().unwrap_or_else(|e| e.into_inner())
}

/// The tags stored in a song, for a tag editor. Empty text means the song does not have the tag.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SongTags {
    pub title: String,
    /// Several artists are separated by `"; "`. The same goes for album artists and genres.
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub year: Option<u32>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    /// In LRC format if they are synced.
    pub lyrics: String,
    /// The picture as it is in the song, not a thumbnail.
    pub cover: Option<Vec<u8>>,
}

/// Changes to a song's tags. `None` leaves a tag as it is. Empty text, 0 and an empty picture
/// remove it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagEdit {
    pub title: Option<String>,
    /// Separate several artists by `;`. The same goes for album artists and genres.
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    /// Plain text or LRC.
    pub lyrics: Option<String>,
    /// JPEG or PNG. Removing it removes all pictures in the song.
    pub cover: Option<Vec<u8>>,
}

/// What several songs have in common, for editing them together. `None` where they differ.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommonTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    /// 0 when no song has one. The same goes for the numbers below.
    pub year: Option<u32>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub lyrics: Option<String>,
    /// Empty when no song has one.
    pub cover: Option<Vec<u8>>,
}

impl CommonTags {
    fn of(tags: SongTags) -> Self {
        Self {
            title: Some(tags.title),
            artist: Some(tags.artist),
            album: Some(tags.album),
            album_artist: Some(tags.album_artist),
            genre: Some(tags.genre),
            year: Some(tags.year.unwrap_or(0)),
            track_no: Some(tags.track_no.unwrap_or(0)),
            disc_no: Some(tags.disc_no.unwrap_or(0)),
            lyrics: Some(tags.lyrics),
            cover: Some(tags.cover.unwrap_or_default()),
        }
    }

    fn narrow(&mut self, other: SongTags) {
        fn keep<T: PartialEq>(common: &mut Option<T>, other: Option<T>) {
            if *common != other {
                *common = None;
            }
        }
        let other = Self::of(other);
        keep(&mut self.title, other.title);
        keep(&mut self.artist, other.artist);
        keep(&mut self.album, other.album);
        keep(&mut self.album_artist, other.album_artist);
        keep(&mut self.genre, other.genre);
        keep(&mut self.year, other.year);
        keep(&mut self.track_no, other.track_no);
        keep(&mut self.disc_no, other.disc_no);
        keep(&mut self.lyrics, other.lyrics);
        keep(&mut self.cover, other.cover);
    }
}

impl Library {
    /// Reads the tags of several tracks from their files. Fails if one cannot be read, because an
    /// edit of all of them would then be based on a guess.
    pub fn common_tags(&self, ids: &[i64]) -> Result<CommonTags> {
        let (first, rest) = ids.split_first().ok_or(Error::NotFound)?;
        let mut common = CommonTags::of(self.song_tags(*first)?);
        for id in rest {
            common.narrow(self.song_tags(*id)?);
        }
        Ok(common)
    }

    /// Reads the tags of a track from its file.
    pub fn song_tags(&self, id: i64) -> Result<SongTags> {
        let path = PathBuf::from(self.track_path(id)?);
        read(&path, tags::file_type(&path)?)
    }

    /// Writes tags into a track's file and updates the library.
    ///
    /// The song is never changed in place. The edit goes to a copy, which replaces the song only
    /// after it was read back and found to have the new tags and exactly the same audio. On an
    /// error, or if the app or the computer crashes, the song is either the old or the new one.
    ///
    /// To edit an album, call this for each track.
    pub fn edit_tags(&self, id: i64, edit: &TagEdit) -> Result<()> {
        let _guard = one_at_a_time();
        let path = self.track_path(id)?;
        if rewrite(Path::new(&path), edit)? {
            self.reindex(&path)?;
        }
        Ok(())
    }

    pub(crate) fn track_path(&self, id: i64) -> Result<String> {
        Ok(self.tracks(&[id])?.pop().ok_or(Error::NotFound)?.path)
    }

    pub(crate) fn reindex(&self, path: &str) -> Result<()> {
        self.reindex_from(path, &File::open(path)?)
    }

    /// `file` is the open song at `path`.
    pub(crate) fn reindex_from(&self, path: &str, file: &File) -> Result<()> {
        // Read the time first. If the file changes again meanwhile, the next scan will notice.
        let meta = file.metadata()?;
        let mut tags = tags::read_from(BufReader::new(file), Path::new(path))?;
        let art_key = tags.cover.take().and_then(|c| self.art.add(&c).ok()).or_else(|| {
            let cover = tags::folder_cover(Path::new(path).parent()?)?;
            self.art.add(&cover).ok()
        });
        store(&self.writer(), path, mtime_ms(&meta), meta.len() as i64, &tags, art_key.as_deref())?;
        Ok(())
    }
}

pub(crate) fn read(path: &Path, kind: FileType) -> Result<SongTags> {
    let file = tags::open(BufReader::new(File::open(path)?), kind)?;
    let number = |key| {
        let number = tags::text(&file, key).and_then(|s| tags::leading_number(&s));
        number.and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
    };
    let lyrics =
        lyrics::embedded_text(&file, || native::read_id3v2(&mut BufReader::new(File::open(path)?), kind))?;
    Ok(SongTags {
        title: tags::text(&file, ItemKey::TrackTitle).unwrap_or_default(),
        artist: all_values(&file, ItemKey::TrackArtist),
        album: tags::text(&file, ItemKey::AlbumTitle).unwrap_or_default(),
        album_artist: all_values(&file, ItemKey::AlbumArtist),
        genre: all_values(&file, ItemKey::Genre),
        year: tags::year(&file).and_then(|y| u32::try_from(y).ok()).filter(|y| *y > 0),
        track_no: number(ItemKey::TrackNumber),
        disc_no: number(ItemKey::DiscNumber),
        lyrics: lyrics.unwrap_or_default(),
        cover: tags::embedded_cover(&file),
    })
}

/// Like [`tags::text`], but with every value of the tag it finds and not only the first.
fn all_values(file: &TaggedFile, key: ItemKey) -> String {
    file.primary_tag()
        .into_iter()
        .chain(file.tags())
        .map(|tag| split(&tag.get_strings(key).collect::<Vec<_>>().join(";")).join(SEPARATOR))
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}

fn split(text: &str) -> Vec<&str> {
    let blank = |c: char| c.is_whitespace() || c == '\0';
    text.split(';').map(|v| v.trim_matches(blank)).filter(|v| !v.is_empty()).collect()
}

impl SongTags {
    /// The tags as they should be after `edit`.
    pub(crate) fn with(&self, edit: &TagEdit) -> Result<SongTags> {
        let text = |new: &Option<String>, old: &str| {
            new.as_deref().map_or(old.to_owned(), |s| s.replace('\0', " ").trim().to_owned())
        };
        let list = |new: &Option<String>, old: &str| {
            new.as_deref().map_or(old.to_owned(), |s| split(&s.replace('\0', ";")).join(SEPARATOR))
        };
        let number = |new: Option<u32>, old| new.map_or(old, |n| Some(n).filter(|n| *n > 0));
        let year = number(edit.year, self.year);
        if edit.year.is_some() && year.is_some_and(|y| !(1000..=9999).contains(&y)) {
            return Err(Error::Edit("the year must have four digits".into()));
        }
        Ok(SongTags {
            title: text(&edit.title, &self.title),
            artist: list(&edit.artist, &self.artist),
            album: text(&edit.album, &self.album),
            album_artist: list(&edit.album_artist, &self.album_artist),
            genre: list(&edit.genre, &self.genre),
            year,
            track_no: number(edit.track_no, self.track_no),
            disc_no: number(edit.disc_no, self.disc_no),
            lyrics: edit
                .lyrics
                .as_deref()
                .map_or(self.lyrics.clone(), |s| lyrics::normalize(&s.replace('\0', " "))),
            cover: match &edit.cover {
                Some(new) => Some(new.clone()).filter(|c| !c.is_empty()),
                None => self.cover.clone(),
            },
        })
    }
}

/// Returns whether anything had to change.
fn rewrite(path: &Path, edit: &TagEdit) -> Result<bool> {
    let kind = tags::file_type(path)?;
    // Replacing a link would leave the song it points to unedited.
    let song = fs::canonicalize(path)?;
    let before = fs::metadata(&song)?;
    let old = read(&song, kind)?;
    let new = old.with(edit)?;
    if new == old {
        return Ok(false);
    }
    if before.permissions().readonly() {
        return Err(Error::Edit("the file is read-only".into()));
    }

    let copy = TempCopy::new(&song)?;
    change(&copy.0, kind, &old, &new)?;
    let now = fs::metadata(&song)?;
    if (now.len(), now.modified()?) != (before.len(), before.modified()?) {
        return Err(Error::Edit("another program changed the song at the same time".into()));
    }
    replace(&copy.0, &song)?;
    // Makes the rename itself survive a power cut. Not every file system can do this.
    #[cfg(unix)]
    if let Some(dir) = song.parent().and_then(|dir| File::open(dir).ok()) {
        let _ = dir.sync_all();
    }
    Ok(true)
}

/// Writes the `new` tags into a copy of a song that has the `old` ones. The copy is good to use only
/// if this succeeds: it then has the new tags and exactly the same audio, and is safely on the disk.
pub(crate) fn change(copy: &Path, kind: FileType, old: &SongTags, new: &SongTags) -> Result<()> {
    let mut file = File::options().read(true).write(true).open(copy)?;
    let sound = audio::fingerprint(BufReader::new(&file), kind)?;
    let mut tags = NativeTags::read(&mut BufReader::new(&file), kind)?;
    apply(&mut tags, old, new)?;
    tags.write(&mut file)?;

    if audio::fingerprint(BufReader::new(&file), kind)? != sound {
        return Err(Error::Edit("the audio would have been damaged".into()));
    }
    if let Some(tag) = first_difference(&read(copy, kind)?, new) {
        return Err(Error::Edit(format!("the file cannot hold this {tag}")));
    }
    Ok(file.sync_all()?)
}

#[cfg(not(windows))]
fn replace(copy: &Path, song: &Path) -> Result<()> {
    Ok(fs::rename(copy, song)?)
}

/// Virus scanners and the search index open a file for a moment right after it was written, so a
/// refusal is only final after some patience.
#[cfg(windows)]
fn replace(copy: &Path, song: &Path) -> Result<()> {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    let mut attempts = 0;
    loop {
        match fs::rename(copy, song) {
            Err(e) if matches!(e.raw_os_error(), Some(ACCESS_DENIED | SHARING_VIOLATION)) => {
                attempts += 1;
                if attempts == 10 {
                    return Err(Error::InUse);
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => return Ok(result?),
        }
    }
}

fn first_difference(a: &SongTags, b: &SongTags) -> Option<&'static str> {
    let same = [
        ("title", a.title == b.title),
        ("artist", a.artist == b.artist),
        ("album", a.album == b.album),
        ("album artist", a.album_artist == b.album_artist),
        ("genre", a.genre == b.genre),
        ("year", a.year == b.year),
        ("track number", a.track_no == b.track_no),
        ("disc number", a.disc_no == b.disc_no),
        ("lyrics", a.lyrics == b.lyrics),
        ("cover", a.cover == b.cover),
    ];
    same.into_iter().find(|(_, same)| !same).map(|(tag, _)| tag)
}

/// Only touches what differs, so a tag that was not edited keeps details that [`SongTags`] does
/// not show, such as the day in a release date.
fn apply(tags: &mut NativeTags, old: &SongTags, new: &SongTags) -> Result<()> {
    let texts = [
        (Field::Title, &old.title, &new.title),
        (Field::Artist, &old.artist, &new.artist),
        (Field::Album, &old.album, &new.album),
        (Field::AlbumArtist, &old.album_artist, &new.album_artist),
        (Field::Genre, &old.genre, &new.genre),
    ];
    for (field, old, new) in texts {
        if old == new {
            continue;
        }
        match field {
            Field::Title | Field::Album if !new.is_empty() => tags.set_text(field, &[new]),
            _ => tags.set_text(field, &split(new)),
        }
    }
    if old.year != new.year {
        tags.set_year(new.year.map(|y| y as u16));
    }
    if old.track_no != new.track_no {
        tags.set_number(Number::Track, new.track_no);
    }
    if old.disc_no != new.disc_no {
        tags.set_number(Number::Disc, new.disc_no);
    }
    if old.lyrics != new.lyrics {
        tags.set_lyrics(&new.lyrics);
    }
    if old.cover != new.cover {
        tags.set_cover(new.cover.as_deref().map(picture).transpose()?)?;
    }
    Ok(())
}

fn picture(data: &[u8]) -> Result<Picture> {
    // Other formats are allowed in some files, but many players do not show them.
    let kind = match image::guess_format(data) {
        Ok(image::ImageFormat::Jpeg) => MimeType::Jpeg,
        Ok(image::ImageFormat::Png) => MimeType::Png,
        _ => return Err(Error::Edit("the cover must be a JPEG or PNG picture".into())),
    };
    image::ImageReader::new(Cursor::new(data)).with_guessed_format()?.into_dimensions()?;
    Ok(Picture::unchecked(data.to_vec()).pic_type(PictureType::CoverFront).mime_type(kind).build())
}

/// A copy next to the original, so that it can replace it in one step. Deleted when dropped,
/// unless it did.
struct TempCopy(PathBuf);

impl TempCopy {
    fn new(song: &Path) -> Result<Self> {
        let name = song.file_name().ok_or(Error::NotFound)?;
        // Always the same name for the same song, so a copy left by a crash is overwritten by the
        // next edit. Hashed, because the name of the song can already be as long as is allowed.
        let hash = blake3::hash(name.as_encoded_bytes()).to_hex();
        let copy = Self(song.with_file_name(format!(".{}.tagedit.tmp", &hash[..16])));
        fs::copy(song, &copy.0)?;
        Ok(copy)
    }
}

impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
