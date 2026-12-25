use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{ItemKey, TagType};

use crate::{Error, Result, native};

/// Extensions we scan. Android and iOS decide separately what they can play.
const AUDIO_EXTENSIONS: &[&str] =
    &["aac", "aif", "aiff", "ape", "flac", "m4a", "m4b", "mp3", "mpc", "oga", "ogg", "opus", "wav", "wv"];

/// Picture files that count as the album cover when a track has none embedded.
const COVER_FILES: &[&str] = &["cover", "folder", "front", "album"];
const COVER_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp"];

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.iter().any(|a| a.eq_ignore_ascii_case(e)))
}

/// Whether [`folder_cover`] may pick this file.
#[cfg(feature = "watch")]
pub fn is_cover(path: &Path) -> bool {
    let is_one_of = |part: Option<&std::ffi::OsStr>, options: &[&str]| {
        part.and_then(|s| s.to_str()).is_some_and(|s| options.iter().any(|o| o.eq_ignore_ascii_case(s)))
    };
    is_one_of(path.file_stem(), COVER_FILES) && is_one_of(path.extension(), COVER_EXTENSIONS)
}

#[derive(Debug, Default)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub year: Option<i64>,
    pub track_no: Option<i64>,
    pub disc_no: Option<i64>,
    pub duration_ms: i64,
    pub track_gain_db: Option<f64>,
    pub album_gain_db: Option<f64>,
    /// Embedded picture, still encoded.
    pub cover: Option<Vec<u8>>,
}

/// Reads the tags of a file whose type is already known, in a form that is the same for every
/// format. Good for reading only: saving it back would lose whatever the common form cannot hold.
pub fn open(mut reader: impl Read + Seek, kind: FileType) -> Result<TaggedFile> {
    let file = Probe::new(&mut reader).set_file_type(kind).read();
    let mut file = file.map_err(|e| Error::Tags(e.to_string()))?;
    // The common form leaves out the pictures of APE tags.
    if matches!(kind, FileType::Ape | FileType::Mpc | FileType::WavPack)
        && let Some(tag) = file.tag_mut(TagType::Ape)
    {
        native::read_ape_pictures(&mut reader, kind)?.into_iter().for_each(|p| tag.push_picture(p));
    }
    Ok(file)
}

pub fn file_type(path: &Path) -> Result<FileType> {
    FileType::from_path(path).ok_or_else(|| Error::Tags("unknown file type".into()))
}

pub fn read(path: &Path) -> Result<Tags> {
    read_from(BufReader::new(File::open(path)?), path)
}

/// Reads the song at `path`, which is already open.
pub fn read_from(mut reader: impl Read + Seek, path: &Path) -> Result<Tags> {
    reader.rewind()?;
    let file = open(reader, file_type(path)?)?;
    let text = |key| text(&file, key);
    let artist = text(ItemKey::TrackArtist).unwrap_or_default();
    Ok(Tags {
        title: text(ItemKey::TrackTitle).unwrap_or_else(|| file_stem(path)),
        album: text(ItemKey::AlbumTitle).unwrap_or_default(),
        album_artist: text(ItemKey::AlbumArtist).unwrap_or_else(|| artist.clone()),
        artist,
        genre: text(ItemKey::Genre).unwrap_or_default(),
        year: year(&file),
        track_no: text(ItemKey::TrackNumber).and_then(|s| leading_number(&s)),
        disc_no: text(ItemKey::DiscNumber).and_then(|s| leading_number(&s)),
        duration_ms: file.properties().duration().as_millis() as i64,
        track_gain_db: text(ItemKey::ReplayGainTrackGain).and_then(|s| decibels(&s)),
        album_gain_db: text(ItemKey::ReplayGainAlbumGain).and_then(|s| decibels(&s)),
        cover: embedded_cover(&file),
    })
}

/// The cover of the song at `path` in its full size, still encoded: the one in the file, or else the
/// one next to it.
pub fn picture_of(path: &Path) -> Option<Vec<u8>> {
    let embedded = read(path).ok().and_then(|tags| tags.cover);
    embedded.or_else(|| folder_cover(path.parent()?))
}

/// First non-empty value of `key`, looking at the main tag before any others. MP3 files often
/// carry an ID3v1 tag that has a field the ID3v2 tag lacks.
pub fn text(file: &TaggedFile, key: ItemKey) -> Option<String> {
    file.primary_tag()
        .into_iter()
        .chain(file.tags())
        .filter_map(|tag| tag.get_string(key))
        .map(|s| s.trim_matches(|c: char| c.is_whitespace() || c == '\0'))
        .find(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn year(file: &TaggedFile) -> Option<i64> {
    text(file, ItemKey::RecordingDate).or_else(|| text(file, ItemKey::Year))?.get(..4)?.parse().ok()
}

pub fn embedded_cover(file: &TaggedFile) -> Option<Vec<u8>> {
    let pictures = || file.tags().iter().flat_map(|t| t.pictures());
    pictures()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| pictures().next())
        .map(|p| p.data().to_vec())
}

/// Cover picture lying next to the tracks in `dir`. Lists the folder, so call it once per folder.
pub fn folder_cover(dir: &Path) -> Option<Vec<u8>> {
    // Reads the folder once instead of probing every name and letter case.
    let files: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    COVER_FILES.iter().find_map(|name| {
        let cover = files.iter().find(|p| {
            let matches = |part: Option<&std::ffi::OsStr>, options: &[&str]| {
                part.and_then(|s| s.to_str())
                    .is_some_and(|s| options.iter().any(|o| o.eq_ignore_ascii_case(s)))
            };
            matches(p.file_stem(), &[name]) && matches(p.extension(), COVER_EXTENSIONS)
        })?;
        std::fs::read(cover).ok()
    })
}

pub fn file_stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// `"3/12"` → 3
pub fn leading_number(text: &str) -> Option<i64> {
    text.split('/').next()?.trim().parse().ok()
}

/// `"-7.25 dB"` → -7.25
fn decibels(text: &str) -> Option<f64> {
    let number = text.trim().trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace());
    number.parse().ok().filter(|v: &f64| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_registers_the_same_formats() {
        let script = include_str!("../../installer/music.iss");
        let list: Vec<String> = AUDIO_EXTENSIONS.iter().map(|e| format!("\"{e}\"")).collect();
        assert!(script.contains(&format!("Extensions[{}] {{{}}}", list.len(), list.join(", "))));
    }
}
