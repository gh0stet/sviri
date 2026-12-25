use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::AudioFile;
use lofty::id3::v2::{Frame, FrameId, Id3v2Tag, Id3v2Version, PopularimeterFrame, UrlLinkFrame};
use lofty::mpeg::MpegFile;
use lofty::tag::{Accessor, TagExt};
use music_core::{Library, LyricsSource, ScanReport, SongTags, SortOrder, TagEdit};
use tempfile::TempDir;

const FORMATS: &[&str] = &["mp3", "aac", "flac", "m4a", "ogg", "opus", "wv", "wav", "aiff"];

struct Fixture {
    dir: TempDir,
    library: Library,
}

impl Fixture {
    /// A library with one song, copied from `tests/fixtures`.
    fn new(source: &str) -> (Self, i64) {
        let f = Self::empty();
        let extension = source.rsplit('.').next().unwrap();
        fs::copy(fixture(source), f.music(&format!("song.{extension}"))).unwrap();
        let id = f.only_track();
        (f, id)
    }

    fn empty() -> Self {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("music")).unwrap();
        let library = Library::open(&dir.path().join("data")).unwrap();
        library.add_folder(&dir.path().join("music")).unwrap();
        Self { dir, library }
    }

    fn music(&self, name: &str) -> PathBuf {
        self.dir.path().join("music").join(name)
    }

    fn scan(&self) -> ScanReport {
        self.library.scan(&AtomicBool::new(false), &|_| {}).unwrap()
    }

    fn only_track(&self) -> i64 {
        assert_eq!(self.scan().failed, []);
        let ids = self.library.track_ids(SortOrder::Title).unwrap();
        assert_eq!(ids.len(), 1);
        ids[0]
    }

    fn file_count(&self) -> usize {
        fs::read_dir(self.dir.path().join("music")).unwrap().count()
    }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn png(shade: u8) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([shade, 0, 0]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn text(s: &str) -> Option<String> {
    Some(s.to_owned())
}

fn everything() -> TagEdit {
    TagEdit {
        title: text(" Обичам те; you "),
        artist: text("Björk;Other One"),
        album: text("The Album"),
        album_artist: text("Various"),
        genre: text("Trip Hop; Rock"),
        year: Some(1997),
        track_no: Some(3),
        disc_no: Some(2),
        lyrics: text("[00:01.00]Первая\r\n[00:02.00]Second"),
        cover: Some(png(9)),
    }
}

#[test]
fn every_format_holds_every_tag() {
    for format in FORMATS {
        let (f, id) = Fixture::new(&format!("tone.{format}"));
        f.library.edit_tags(id, &everything()).unwrap_or_else(|e| panic!("{format}: {e}"));

        let expected = SongTags {
            title: "Обичам те; you".into(),
            artist: "Björk; Other One".into(),
            album: "The Album".into(),
            album_artist: "Various".into(),
            genre: "Trip Hop; Rock".into(),
            year: Some(1997),
            track_no: Some(3),
            disc_no: Some(2),
            lyrics: "[00:01.00]Первая\n[00:02.00]Second".into(),
            cover: Some(png(9)),
        };
        assert_eq!(f.library.song_tags(id).unwrap(), expected, "{format}");

        // The library knows without a scan, and the scan finds nothing new.
        let track = f.library.tracks(&[id]).unwrap().remove(0);
        assert_eq!((track.title.as_str(), track.album.as_str()), ("Обичам те; you", "The Album"));
        assert!(track.art_key.is_some());
        assert_eq!(f.library.search("bjork album").unwrap(), [id], "{format}");
        assert_eq!(f.scan().unchanged, 1, "{format}");
        assert_eq!(f.file_count(), 1, "{format}: no copy left behind");

        let removed = TagEdit {
            title: text(""),
            artist: text(""),
            album: text(""),
            album_artist: text(" ; "),
            genre: text(""),
            year: Some(0),
            track_no: Some(0),
            disc_no: Some(0),
            lyrics: text(""),
            cover: Some(vec![]),
        };
        f.library.edit_tags(id, &removed).unwrap_or_else(|e| panic!("{format}: {e}"));
        assert_eq!(f.library.song_tags(id).unwrap(), SongTags::default(), "{format}");
        assert_eq!(f.library.tracks(&[id]).unwrap()[0].title, "song", "{format}");
    }
}

#[test]
fn growing_and_shrinking_tags_is_safe_in_every_format() {
    for format in FORMATS {
        let (f, id) = Fixture::new(&format!("tone.{format}"));
        // Long enough to need several Ogg pages and to push the audio far along in the others.
        for length in [200_000, 10, 70_000, 0] {
            let edit = TagEdit { lyrics: Some("la ".repeat(length).trim().to_owned()), ..Default::default() };
            f.library.edit_tags(id, &edit).unwrap_or_else(|e| panic!("{format} {length}: {e}"));
        }
    }
}

#[test]
fn an_edit_keeps_what_it_does_not_mention() {
    let (f, id) = Fixture::new("tone.mp3");
    let path = f.music("song.mp3");
    let read = || {
        let mut file = fs::File::open(&path).unwrap();
        MpegFile::read_from(&mut file, ParseOptions::new()).unwrap().remove_id3v2().unwrap()
    };
    let mut tag = Id3v2Tag::new();
    tag.set_artist("Someone".into());
    tag.set_track(3);
    tag.set_track_total(12);
    let rating = Frame::Popularimeter(PopularimeterFrame::new("someone@example.com", 200, 7));
    let link = Frame::Url(UrlLinkFrame::new(FrameId::new("WOAR").unwrap(), "https://example.com"));
    tag.insert(rating.clone());
    tag.insert(link.clone());
    tag.save_to_path(&path, WriteOptions::new().use_id3v23(true)).unwrap();
    f.scan();

    let edit = TagEdit { title: text("New"), track_no: Some(4), year: Some(2001), ..Default::default() };
    f.library.edit_tags(id, &edit).unwrap();
    let tag = read();
    assert_eq!(tag.title().as_deref(), Some("New"));
    assert_eq!(tag.artist().as_deref(), Some("Someone"));
    assert_eq!((tag.track(), tag.track_total()), (Some(4), Some(12)));
    assert_eq!(tag.date().map(|d| d.year), Some(2001));
    assert_eq!(tag.original_version(), Id3v2Version::V3);
    assert!((&tag).into_iter().any(|frame| *frame == rating));
    assert!((&tag).into_iter().any(|frame| *frame == link));
}

#[test]
fn an_edit_that_changes_nothing_does_not_write() {
    let (f, id) = Fixture::new("tone.flac");
    f.library.edit_tags(id, &everything()).unwrap();
    let modified = || fs::metadata(f.music("song.flac")).unwrap().modified().unwrap();
    let before = modified();
    f.library.edit_tags(id, &everything()).unwrap();
    f.library.edit_tags(id, &TagEdit::default()).unwrap();
    assert_eq!(modified(), before);
}

#[test]
fn a_refused_edit_leaves_the_song_alone() {
    let refused = [
        // lofty breaks the audio of fragmented files.
        ("fragmented.m4a", TagEdit { title: text("New"), ..Default::default() }),
        ("tone.mp3", TagEdit { cover: Some(b"not a picture".to_vec()), ..Default::default() }),
        ("tone.mp3", TagEdit { year: Some(99), ..Default::default() }),
        // MP4 has 16 bits for it.
        ("tone.m4a", TagEdit { track_no: Some(70_000), ..Default::default() }),
    ];
    for (source, edit) in refused {
        let (f, id) = Fixture::new(source);
        let path = f.library.tracks(&[id]).unwrap().remove(0).path;
        assert!(f.library.edit_tags(id, &edit).is_err(), "{source}");
        assert_eq!(fs::read(path).unwrap(), fs::read(fixture(source)).unwrap(), "{source}");
        assert_eq!(f.file_count(), 1, "{source}");
    }
}

#[test]
fn read_only_and_missing_songs_are_refused() {
    let (f, id) = Fixture::new("tone.mp3");
    let path = f.music("song.mp3");
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).unwrap();
    assert!(f.library.edit_tags(id, &everything()).is_err());
    assert_eq!(fs::read(&path).unwrap(), fs::read(fixture("tone.mp3")).unwrap());

    fs::set_permissions(&path, writable).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(f.library.edit_tags(id, &everything()).is_err());
    assert!(f.library.edit_tags(id + 1, &everything()).is_err());
    assert_eq!(f.file_count(), 0);
}

/// The song is open the way FFmpeg and many players open files, which stops Windows from
/// replacing it.
#[cfg(windows)]
#[test]
fn a_song_that_another_program_keeps_open_is_refused_until_it_is_closed() {
    use std::os::windows::fs::OpenOptionsExt;
    let (f, id) = Fixture::new("tone.mp3");
    let path = f.music("song.mp3");
    let open = fs::OpenOptions::new().read(true).share_mode(1 | 2).open(&path).unwrap();
    assert!(matches!(f.library.edit_tags(id, &everything()), Err(music_core::Error::InUse)));
    assert_eq!(fs::read(&path).unwrap(), fs::read(fixture("tone.mp3")).unwrap());
    assert_eq!(f.file_count(), 1);
    drop(open);
    f.library.edit_tags(id, &everything()).unwrap();
}

#[test]
fn common_tags_are_the_ones_that_all_songs_share() {
    let f = Fixture::empty();
    fs::copy(fixture("tone.mp3"), f.music("a.mp3")).unwrap();
    fs::copy(fixture("tone.flac"), f.music("b.flac")).unwrap();
    f.scan();
    let ids = f.library.track_ids(SortOrder::Title).unwrap();
    for (id, title) in ids.iter().zip(["One", "Two"]) {
        let edit = TagEdit { title: text(title), disc_no: Some(0), ..everything() };
        f.library.edit_tags(*id, &edit).unwrap();
    }
    let common = f.library.common_tags(&ids).unwrap();
    assert_eq!((common.title, common.disc_no), (None, Some(0)));
    assert_eq!((common.album.as_deref(), common.year), (Some("The Album"), Some(1997)));
    assert_eq!(common.cover, Some(png(9)));
    fs::remove_file(f.music("a.mp3")).unwrap();
    assert!(f.library.common_tags(&ids).is_err());
}

#[test]
fn a_copy_left_by_a_crash_is_ignored_and_replaced() {
    let (f, id) = Fixture::new("tone.mp3");
    let name = blake3::hash(b"song.mp3").to_hex();
    let left = f.music(&format!(".{}.tagedit.tmp", &name[..16]));
    fs::write(&left, "half a song").unwrap();
    assert_eq!((f.scan().unchanged, f.scan().added), (1, 0));
    f.library.edit_tags(id, &everything()).unwrap();
    assert!(!left.exists());
}

#[cfg(unix)]
#[test]
fn a_linked_song_is_edited_where_it_is() {
    let f = Fixture::empty();
    let real = f.dir.path().join("real.mp3");
    fs::copy(fixture("tone.mp3"), &real).unwrap();
    std::os::unix::fs::symlink(&real, f.music("link.mp3")).unwrap();
    let id = f.only_track();
    f.library.edit_tags(id, &everything()).unwrap();
    assert!(fs::symlink_metadata(f.music("link.mp3")).unwrap().is_symlink());
    assert_ne!(fs::read(&real).unwrap(), fs::read(fixture("tone.mp3")).unwrap());
}

#[test]
fn lyrics_come_from_the_song_or_the_file_beside_it() {
    let (f, id) = Fixture::new("tone.flac");
    let source = || f.library.lyrics(id).unwrap().map(|l| (l.source, l.synced, l.lines[0].text.clone()));
    let embed = |lyrics: &str| {
        f.library.edit_tags(id, &TagEdit { lyrics: text(lyrics), ..Default::default() }).unwrap();
    };
    assert_eq!(source(), None);

    fs::write(f.music("song.lrc"), "beside").unwrap();
    assert_eq!(source(), Some((LyricsSource::LrcFile, false, "beside".into())));
    embed("inside");
    assert_eq!(source(), Some((LyricsSource::Embedded, false, "inside".into())));
    fs::write(f.music("song.lrc"), "[ti:x]\n[00:01.00]beside").unwrap();
    assert_eq!(source(), Some((LyricsSource::LrcFile, true, "beside".into())), "synced wins");
    embed("[00:01.00]inside");
    assert_eq!(source(), Some((LyricsSource::Embedded, true, "inside".into())));
}
