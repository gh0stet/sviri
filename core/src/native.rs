//! Tags in the form each format stores them.
//!
//! lofty also has one common form for all formats. Saving that back loses data: it rewrites star
//! ratings, and drops artist links and some credits. So edits go to the original form, where
//! everything that is not edited stays as it was.

use std::fs::File;
use std::io::{Read, Seek};

use lofty::TextEncoding;
use lofty::aac::AacFile;
use lofty::ape::{APE_PICTURE_TYPES, ApeFile, ApeItem, ApeTag};
use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, FileType};
use lofty::flac::FlacFile;
use lofty::id3::v1::Id3v1Tag;
use lofty::id3::v2::{
    Frame, FrameId, Id3v2Tag, Id3v2Version, TextInformationFrame, TimestampFrame, UnsynchronizedTextFrame,
};
use lofty::iff::aiff::{AiffFile, AiffTextChunks};
use lofty::iff::wav::{RiffInfoList, WavFile};
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::musepack::MpcFile;
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OggPictureStorage, OpusFile, VorbisFile};
use lofty::picture::{Picture, PictureType};
use lofty::tag::items::Timestamp;
use lofty::tag::{Accessor, ItemValue, TagExt};
use lofty::wavpack::WavPackFile;

use crate::lyrics::is_synced_frame;
use crate::{Error, Result};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Genre,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Number {
    Track,
    Disc,
}

/// All tags of one file. Many files have more than one kind, and players differ in which one they
/// read, so an edit goes to every kind that is there.
#[derive(Default)]
pub struct NativeTags {
    id3v2: Option<Id3v2Tag>,
    /// Keep the ID3 version of the file. Some players, car radios above all, only know 2.3.
    id3v23: bool,
    /// FLAC keeps its pictures outside of the tag, so it is handled as a whole.
    flac: Option<FlacFile>,
    vorbis: Option<VorbisComments>,
    mp4: Option<Ilst>,
    ape: Option<ApeTag>,
    id3v1: Option<Id3v1Tag>,
    riff: Option<RiffInfoList>,
    aiff: Option<AiffTextChunks>,
}

fn parse<T: AudioFile>(file: &mut (impl Read + Seek)) -> Result<T> {
    file.rewind()?;
    T::read_from(file, ParseOptions::new().read_properties(false)).map_err(|e| Error::Tags(e.to_string()))
}

pub fn read_id3v2(file: &mut (impl Read + Seek), kind: FileType) -> Result<Option<Id3v2Tag>> {
    Ok(match kind {
        FileType::Mpeg => parse::<MpegFile>(file)?.remove_id3v2(),
        FileType::Aac => parse::<AacFile>(file)?.remove_id3v2(),
        FileType::Aiff => parse::<AiffFile>(file)?.remove_id3v2(),
        FileType::Wav => parse::<WavFile>(file)?.remove_id3v2(),
        _ => None,
    })
}

fn read_ape(file: &mut (impl Read + Seek), kind: FileType) -> Result<Option<ApeTag>> {
    Ok(match kind {
        FileType::Ape => parse::<ApeFile>(file)?.remove_ape(),
        FileType::Mpc => parse::<MpcFile>(file)?.remove_ape(),
        FileType::WavPack => parse::<WavPackFile>(file)?.remove_ape(),
        _ => None,
    })
}

pub fn read_ape_pictures(file: &mut (impl Read + Seek), kind: FileType) -> Result<Vec<Picture>> {
    let Some(tag) = read_ape(file, kind)? else { return Ok(Vec::new()) };
    let pictures = APE_PICTURE_TYPES.into_iter().filter_map(|key| match tag.get(key)?.value() {
        ItemValue::Binary(data) => Picture::from_ape_bytes(key, data).ok(),
        _ => None,
    });
    Ok(pictures.collect())
}

impl NativeTags {
    /// Reads the tags, adding an empty one of the usual kind for the format if there is none.
    pub fn read(file: &mut (impl Read + Seek), kind: FileType) -> Result<Self> {
        let mut tags = Self::default();
        match kind {
            FileType::Mpeg => {
                let mut f: MpegFile = parse(file)?;
                tags.set_id3v2(f.remove_id3v2());
                tags.id3v1 = f.remove_id3v1();
                tags.ape = f.remove_ape();
            }
            FileType::Aac => {
                let mut f: AacFile = parse(file)?;
                tags.set_id3v2(f.remove_id3v2());
                tags.id3v1 = f.remove_id3v1();
            }
            FileType::Wav => {
                let mut f: WavFile = parse(file)?;
                tags.set_id3v2(f.remove_id3v2());
                tags.riff = f.remove_riff_info();
            }
            FileType::Aiff => {
                let mut f: AiffFile = parse(file)?;
                tags.set_id3v2(f.remove_id3v2());
                tags.aiff = f.remove_text_chunks();
            }
            FileType::Flac => {
                let mut f: FlacFile = parse(file)?;
                if f.vorbis_comments().is_none() {
                    f.set_vorbis_comments(VorbisComments::default());
                }
                // It cannot be written. This only leaves it out here, it stays in the file.
                f.remove_id3v2();
                tags.flac = Some(f);
            }
            FileType::Vorbis => tags.vorbis = Some(parse::<VorbisFile>(file)?.remove_vorbis_comments()),
            FileType::Opus => tags.vorbis = Some(parse::<OpusFile>(file)?.remove_vorbis_comments()),
            FileType::Mp4 => tags.mp4 = Some(parse::<Mp4File>(file)?.remove_ilst().unwrap_or_default()),
            FileType::Ape => {
                let mut f: ApeFile = parse(file)?;
                tags.ape = Some(f.remove_ape().unwrap_or_default());
                tags.id3v1 = f.remove_id3v1();
            }
            FileType::Mpc => {
                let mut f: MpcFile = parse(file)?;
                tags.ape = Some(f.remove_ape().unwrap_or_default());
                tags.id3v1 = f.remove_id3v1();
            }
            FileType::WavPack => {
                let mut f: WavPackFile = parse(file)?;
                tags.ape = Some(f.remove_ape().unwrap_or_default());
                tags.id3v1 = f.remove_id3v1();
            }
            _ => return Err(Error::Edit("this type of file is not supported".into())),
        }
        Ok(tags)
    }

    fn set_id3v2(&mut self, tag: Option<Id3v2Tag>) {
        // Version 2.3 is the safest choice for a new tag, for the same reason as above.
        self.id3v23 = tag.as_ref().is_none_or(|t| t.original_version() != Id3v2Version::V4 && fits_id3v23(t));
        self.id3v2 = Some(tag.unwrap_or_default());
    }

    pub fn write(&self, file: &mut File) -> Result<()> {
        fn save(tag: &Option<impl TagExt>, file: &mut File, options: WriteOptions) -> Result<()> {
            if let Some(tag) = tag {
                file.rewind()?;
                tag.save_to(file, options).map_err(|e| Error::Edit(e.to_string()))?;
            }
            Ok(())
        }
        let options = WriteOptions::new().use_id3v23(self.id3v23);
        save(&self.id3v2, file, options)?;
        save(&self.vorbis, file, options)?;
        save(&self.mp4, file, options)?;
        save(&self.ape, file, options)?;
        save(&self.id3v1, file, options)?;
        save(&self.riff, file, options)?;
        save(&self.aiff, file, options)?;
        if let Some(flac) = &self.flac {
            file.rewind()?;
            flac.save_to(file, options).map_err(|e| Error::Edit(e.to_string()))?;
        }
        Ok(())
    }

    fn vorbis_mut(&mut self) -> Option<&mut VorbisComments> {
        self.vorbis.as_mut().or_else(|| self.flac.as_mut()?.vorbis_comments_mut())
    }

    /// No values removes the field.
    pub fn set_text(&mut self, field: Field, values: &[&str]) {
        if let Some(tag) = &mut self.id3v2 {
            let (id, other_names): (_, &[&str]) = match field {
                Field::Title => ("TIT2", &[]),
                Field::Artist => ("TPE1", &[]),
                Field::Album => ("TALB", &[]),
                Field::AlbumArtist => ("TPE2", &["ALBUMARTIST", "ALBUM ARTIST"]),
                Field::Genre => ("TCON", &[]),
            };
            other_names.iter().for_each(|name| drop(tag.remove_user_text(name)));
            // Version 2.3 has no way to store several values.
            let text = values.join(if self.id3v23 { "; " } else { "\0" });
            set_frame(tag, id, &text);
        }
        if let Some(tag) = self.vorbis_mut() {
            let keys: &[&str] = match field {
                Field::Title => &["TITLE"],
                Field::Artist => &["ARTIST"],
                Field::Album => &["ALBUM"],
                Field::AlbumArtist => &["ALBUMARTIST", "ALBUM ARTIST"],
                Field::Genre => &["GENRE"],
            };
            set_vorbis(tag, keys, values);
        }
        if let Some(tag) = &mut self.mp4 {
            let id = AtomIdent::Fourcc(match field {
                Field::Title => *b"\xa9nam",
                Field::Artist => *b"\xa9ART",
                Field::Album => *b"\xa9alb",
                Field::AlbumArtist => *b"aART",
                Field::Genre => *b"\xa9gen",
            });
            set_atom(tag, id, values);
        }
        if let Some(tag) = &mut self.ape {
            let keys: &[&str] = match field {
                Field::Title => &["Title"],
                Field::Artist => &["Artist"],
                Field::Album => &["Album"],
                Field::AlbumArtist => &["Album Artist", "ALBUMARTIST"],
                Field::Genre => &["Genre"],
            };
            set_ape(tag, keys, &values.join("\0"));
        }
        let text = values.join("; ");
        set_basic(&mut self.id3v1, field, &text);
        set_basic(&mut self.riff, field, &text);
        set_basic(&mut self.aiff, field, &text);
    }

    pub fn set_year(&mut self, year: Option<u16>) {
        fn set(tag: &mut Option<impl Accessor>, year: Option<u16>) {
            let Some(tag) = tag else { return };
            tag.remove_date();
            if let Some(year) = year {
                tag.set_date(Timestamp { year, ..Timestamp::default() });
            }
        }
        if let Some(tag) = &mut self.id3v2 {
            tag.remove_date();
            if let Some(year) = year {
                // `set_date` writes a text frame, which is dropped when saving as version 2.3.
                let date = Timestamp { year, ..Timestamp::default() };
                let id = FrameId::Valid("TDRC".into());
                tag.insert(Frame::Timestamp(TimestampFrame::new(id, TextEncoding::UTF8, date)));
            }
        }
        if let Some(tag) = self.vorbis_mut() {
            let text = year.map(|y| y.to_string());
            set_vorbis(tag, &["DATE", "YEAR"], text.as_deref().as_slice());
        }
        set(&mut self.mp4, year);
        set(&mut self.ape, year);
        set(&mut self.id3v1, year);
        set(&mut self.riff, year);
    }

    /// Changes a track or disc number and keeps the total that may come with it.
    pub fn set_number(&mut self, which: Number, number: Option<u32>) {
        fn set(tag: &mut Option<impl Accessor>, which: Number, number: Option<u32>) {
            let Some(tag) = tag else { return };
            match (which, number) {
                (Number::Track, Some(n)) => tag.set_track(n),
                (Number::Track, None) => tag.remove_track(),
                (Number::Disc, Some(n)) => tag.set_disk(n),
                (Number::Disc, None) => tag.remove_disk(),
            }
        }
        if let Some(tag) = self.vorbis_mut() {
            let keys: &[&str] = match which {
                Number::Track => &["TRACKNUMBER", "TRACKNUM"],
                Number::Disc => &["DISCNUMBER"],
            };
            let total =
                tag.get(keys[0]).and_then(|old| old.split_once('/')).map(|(_, total)| total.to_owned());
            let text = number.map(|n| total.map_or(n.to_string(), |total| format!("{n}/{total}")));
            set_vorbis(tag, keys, text.as_deref().as_slice());
        }
        set(&mut self.id3v2, which, number);
        set(&mut self.mp4, which, number);
        set(&mut self.ape, which, number);
        // This one has a single byte for the number.
        set(&mut self.id3v1, which, number.filter(|n| *n <= 255));
        set(&mut self.riff, which, number);
    }

    /// Replaces the lyrics. Empty text removes them.
    pub fn set_lyrics(&mut self, text: &str) {
        if let Some(tag) = &mut self.id3v2 {
            // The new text can be synced as well, as LRC. A second copy could only disagree.
            tag.retain(|frame| !is_synced_frame(frame));
            let mut first = true;
            tag.retain_mut(|frame| match frame {
                Frame::UnsynchronizedText(lyrics) if !text.is_empty() && first => {
                    first = false;
                    lyrics.content = text.to_owned().into();
                    true
                }
                // The others are translations.
                Frame::UnsynchronizedText(_) => !text.is_empty(),
                _ => true,
            });
            if first && !text.is_empty() {
                let lyrics = UnsynchronizedTextFrame::new(TextEncoding::UTF8, *b"und", "", text.to_owned());
                tag.insert(Frame::UnsynchronizedText(lyrics));
            }
        }
        let values: &[&str] = if text.is_empty() { &[] } else { &[text] };
        if let Some(tag) = self.vorbis_mut() {
            set_vorbis(tag, &["LYRICS", "UNSYNCEDLYRICS"], values);
        }
        if let Some(tag) = &mut self.mp4 {
            set_atom(tag, AtomIdent::Fourcc(*b"\xa9lyr"), values);
        }
        if let Some(tag) = &mut self.ape {
            set_ape(tag, &["Lyrics", "UnsyncedLyrics"], text);
        }
    }

    /// Replaces the front cover, or removes all pictures.
    pub fn set_cover(&mut self, cover: Option<Picture>) -> Result<()> {
        // Many files have their cover labelled as "other".
        const COVERS: [PictureType; 2] = [PictureType::CoverFront, PictureType::Other];

        if let Some(tag) = &mut self.id3v2 {
            tag.retain(|frame| match frame {
                Frame::Picture(p) => cover.is_some() && !COVERS.contains(&p.picture.pic_type()),
                _ => true,
            });
            if let Some(cover) = &cover {
                tag.insert_picture(cover.clone());
            }
        }
        fn set(storage: &mut impl OggPictureStorage, cover: &Option<Picture>) -> Result<()> {
            let Some(cover) = cover else {
                storage.remove_pictures();
                return Ok(());
            };
            COVERS.into_iter().for_each(|kind| storage.remove_picture_type(kind));
            storage.insert_picture(cover.clone(), None).map_err(|e| Error::Edit(e.to_string()))?;
            Ok(())
        }
        if let Some(tag) = &mut self.vorbis {
            set(tag, &cover)?;
        }
        if let Some(flac) = &mut self.flac {
            set(flac, &cover)?;
            // A FLAC file can also have pictures inside its tag.
            if let Some(tag) = flac.vorbis_comments_mut() {
                tag.remove_pictures();
            }
        }
        if let Some(tag) = &mut self.mp4 {
            tag.remove_pictures();
            if let Some(cover) = &cover {
                tag.insert_picture(cover.clone());
            }
        }
        if let Some(tag) = &mut self.ape {
            for kind in APE_PICTURE_TYPES {
                if cover.is_none() || COVERS.contains(&PictureType::from_ape_key(kind)) {
                    tag.remove(kind);
                }
            }
            if let Some(cover) = &cover {
                let value = ItemValue::Binary(cover.as_ape_bytes());
                let item = ApeItem::new("Cover Art (Front)".into(), value);
                tag.insert(item.map_err(|e| Error::Edit(e.to_string()))?);
            }
        }
        Ok(())
    }
}

/// Whether saving as version 2.3 keeps everything. Files from some programs have fields that are
/// only allowed in 2.4, and those would be dropped.
fn fits_id3v23(tag: &Id3v2Tag) -> bool {
    const ONLY_IN_24: &[&str] = &[
        "ASPI", "EQU2", "RVA2", "SEEK", "SIGN", "TDEN", "TDRL", "TDTG", "TMOO", "TPRO", "TSOA", "TSOP",
        "TSOT", "TSST",
    ];
    !tag.into_iter().any(|frame| {
        ONLY_IN_24.contains(&frame.id().as_str())
            || matches!(frame, Frame::Text(TextInformationFrame { value, .. }) if value.contains('\0'))
    })
}

fn set_frame(tag: &mut Id3v2Tag, id: &'static str, text: &str) {
    let id = FrameId::Valid(id.into());
    tag.remove(&id).for_each(drop);
    if !text.is_empty() {
        tag.insert(Frame::Text(TextInformationFrame::new(id, TextEncoding::UTF8, text.to_owned())));
    }
}

/// Removes all of `keys` and stores `values` under the first one.
fn set_vorbis(tag: &mut VorbisComments, keys: &[&str], values: &[&str]) {
    // Keys can be in any case, but `VorbisComments::remove` only finds an exact match.
    let items: Vec<_> = tag.take_items().collect();
    for (key, value) in items {
        if !keys.iter().any(|k| k.eq_ignore_ascii_case(&key)) {
            tag.push(key, value);
        }
    }
    values.iter().for_each(|value| tag.push(keys[0].to_owned(), value.to_string()));
}

fn set_atom(tag: &mut Ilst, id: AtomIdent<'static>, values: &[&str]) {
    tag.remove(&id).for_each(drop);
    let values = values.iter().map(|v| AtomData::UTF8(v.to_string())).collect();
    if let Some(atom) = Atom::from_collection(id, values) {
        tag.insert(atom);
    }
}

fn set_ape(tag: &mut ApeTag, keys: &[&str], text: &str) {
    keys.iter().for_each(|key| tag.remove(key));
    if !text.is_empty()
        && let Ok(item) = ApeItem::new(keys[0].to_owned(), ItemValue::Text(text.to_owned()))
    {
        tag.insert(item);
    }
}

/// For the simple old tags that come in addition to a better one.
fn set_basic(tag: &mut Option<impl Accessor>, field: Field, text: &str) {
    let Some(tag) = tag else { return };
    match field {
        Field::Title => tag.remove_title(),
        Field::Artist => tag.remove_artist(),
        Field::Album => tag.remove_album(),
        Field::Genre => tag.remove_genre(),
        Field::AlbumArtist => {}
    }
    if text.is_empty() {
        return;
    }
    match field {
        Field::Title => tag.set_title(text.to_owned()),
        Field::Artist => tag.set_artist(text.to_owned()),
        Field::Album => tag.set_album(text.to_owned()),
        Field::Genre => tag.set_genre(text.to_owned()),
        Field::AlbumArtist => {}
    }
}
