use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use lofty::config::WriteOptions;
use lofty::picture::{Picture, PictureType};
use lofty::tag::{ItemKey, Tag, TagExt, TagType};
use music_core::{Library, ScanReport, SortOrder};
use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
    library: Library,
}

impl Fixture {
    fn new() -> Self {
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

    fn titles(&self, ids: &[i64]) -> Vec<String> {
        self.library.tracks(ids).unwrap().into_iter().map(|t| t.title).collect()
    }

    fn all(&self) -> Vec<String> {
        self.titles(&self.library.track_ids(SortOrder::Title).unwrap())
    }

    fn find(&self, text: &str) -> Vec<String> {
        self.titles(&self.library.search(text).unwrap())
    }
}

/// Writes a real audio file. `length` changes its size and duration.
fn song(path: &Path, length: u32, tags: &[(ItemKey, &str)], cover: Option<Vec<u8>>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(path, spec).unwrap();
    (0..length).for_each(|n| wav.write_sample((n % 100) as i16).unwrap());
    wav.finalize().unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    for (key, value) in tags {
        assert!(tag.insert_text(*key, value.to_string()));
    }
    if let Some(data) = cover {
        tag.push_picture(Picture::unchecked(data).pic_type(PictureType::CoverFront).build());
    }
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

fn png(shade: u8, width: u32, height: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(width, height, image::Rgb([shade, 0, 0]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn reads_tags_and_sorts_like_a_person_would() {
    let f = Fixture::new();
    song(&f.music("b.wav"), 16000, &[(ItemKey::TrackTitle, "élan"), (ItemKey::TrackArtist, "Zed")], None);
    song(&f.music("a.wav"), 8000, &[(ItemKey::TrackTitle, "Zoo"), (ItemKey::TrackArtist, "Abe")], None);
    song(&f.music("sub/No Tags.wav"), 8000, &[], None);
    fs::write(f.music("notes.txt"), "not music").unwrap();

    let report = f.scan();
    assert_eq!((report.added, report.failed.len()), (3, 0));
    assert_eq!(f.all(), ["élan", "No Tags", "Zoo"]);
    let by_artist = f.library.track_ids(SortOrder::Artist).unwrap();
    assert_eq!(f.titles(&by_artist), ["No Tags", "Zoo", "élan"]);
    assert_eq!(f.library.tracks(&by_artist[2..]).unwrap()[0].duration_ms, 2000);
}

#[test]
fn knows_how_loud_tagged_songs_are() {
    let f = Fixture::new();
    let gains = [(ItemKey::ReplayGainTrackGain, "-7.5 dB"), (ItemKey::ReplayGainAlbumGain, "+2 dB")];
    song(&f.music("a.wav"), 8000, &gains, None);
    song(&f.music("b.wav"), 9000, &[], None);
    f.scan();
    let mut ids = f.library.track_ids(SortOrder::Title).unwrap();
    ids.push(-1);
    let expected = [(Some(-7.5), Some(2.0)), (None, None), (None, None)];
    assert_eq!(f.library.gains(&ids).unwrap(), expected);
}

#[test]
fn rescan_only_touches_what_changed() {
    let f = Fixture::new();
    song(&f.music("a.wav"), 8000, &[(ItemKey::TrackTitle, "One")], None);
    song(&f.music("b.wav"), 8000, &[(ItemKey::TrackTitle, "Two")], None);
    f.scan();
    let ids = f.library.track_ids(SortOrder::Title).unwrap();

    song(&f.music("b.wav"), 9000, &[(ItemKey::TrackTitle, "Two again")], None);
    let report = f.scan();
    assert_eq!((report.added, report.updated, report.unchanged), (0, 1, 1));
    assert_eq!(f.all(), ["One", "Two again"]);
    assert_eq!(f.library.track_ids(SortOrder::Title).unwrap(), ids);
    // The search index follows edits.
    assert_eq!(f.find("again"), ["Two again"]);
}

#[test]
fn deleted_file_is_hidden_and_comes_back_with_the_same_id() {
    let f = Fixture::new();
    song(&f.music("a.wav"), 8000, &[(ItemKey::TrackTitle, "One")], None);
    f.scan();
    let ids = f.library.track_ids(SortOrder::Title).unwrap();
    let parked = f.dir.path().join("parked.wav");

    fs::rename(f.music("a.wav"), &parked).unwrap();
    assert_eq!(f.scan().missing, 1);
    assert!(f.all().is_empty());
    assert!(f.find("one").is_empty());
    assert_eq!(f.scan().missing, 0, "already known to be missing");

    fs::rename(&parked, f.music("a.wav")).unwrap();
    f.scan();
    assert_eq!(f.library.track_ids(SortOrder::Title).unwrap(), ids);
}

#[test]
fn moved_file_keeps_its_id() {
    let f = Fixture::new();
    song(&f.music("a.wav"), 8000, &[(ItemKey::TrackTitle, "One")], None);
    f.scan();
    let ids = f.library.track_ids(SortOrder::Title).unwrap();

    fs::create_dir(f.music("new")).unwrap();
    fs::rename(f.music("a.wav"), f.music("new/renamed.wav")).unwrap();
    let report = f.scan();
    assert_eq!((report.moved, report.added, report.missing), (1, 0, 0));
    assert_eq!(f.library.track_ids(SortOrder::Title).unwrap(), ids);
    assert!(f.library.tracks(&ids).unwrap()[0].path.ends_with("renamed.wav"));
}

#[test]
fn unplugged_drive_keeps_its_tracks() {
    let f = Fixture::new();
    song(&f.music("a.wav"), 8000, &[(ItemKey::TrackTitle, "One")], None);
    f.scan();
    fs::rename(f.dir.path().join("music"), f.dir.path().join("unplugged")).unwrap();
    let report = f.scan();
    assert_eq!((report.unavailable.len(), report.missing), (1, 0));
    assert_eq!(f.all(), ["One"]);
}

#[test]
fn removed_folder_hides_its_tracks() {
    let f = Fixture::new();
    song(&f.music("a.wav"), 8000, &[], None);
    f.scan();
    f.library.remove_folder(&f.library.folders().unwrap()[0]).unwrap();
    f.scan();
    assert!(f.all().is_empty());
}

#[test]
fn search_matches_word_starts_across_fields_and_ignores_accents() {
    let f = Fixture::new();
    song(
        &f.music("a.wav"),
        8000,
        &[(ItemKey::TrackTitle, "Hyperballad"), (ItemKey::TrackArtist, "Björk")],
        None,
    );
    song(
        &f.music("b.wav"),
        8000,
        &[(ItemKey::TrackTitle, "Björk Tribute"), (ItemKey::TrackArtist, "Band")],
        None,
    );
    f.scan();
    assert_eq!(f.find("bjork hyp"), ["Hyperballad"]);
    assert_eq!(f.find("BJ"), ["Björk Tribute", "Hyperballad"], "title matches first");
    assert!(f.find("ballad").is_empty());
    assert!(f.find("\"* OR").is_empty());
    assert!(f.find("").is_empty());
}

#[test]
fn covers_are_square_shared_and_optional() {
    let f = Fixture::new();
    song(&f.music("1/a.wav"), 8000, &[(ItemKey::TrackTitle, "A")], Some(png(1, 600, 400)));
    song(&f.music("1/b.wav"), 8000, &[(ItemKey::TrackTitle, "B")], Some(png(1, 600, 400)));
    song(&f.music("2/c.wav"), 8000, &[(ItemKey::TrackTitle, "C")], None);
    fs::write(f.music("2/Folder.PNG"), png(2, 300, 300)).unwrap();
    song(&f.music("3/d.wav"), 8000, &[(ItemKey::TrackTitle, "D")], Some(b"not a picture".to_vec()));
    assert!(f.scan().failed.is_empty());

    let ids = f.library.track_ids(SortOrder::Title).unwrap();
    let keys: Vec<_> = f.library.tracks(&ids).unwrap().into_iter().map(|t| t.art_key).collect();
    assert_eq!(keys[0], keys[1]);
    assert!(keys[0].is_some() && keys[2].is_some() && keys[0] != keys[2]);
    assert_eq!(keys[3], None);
    let thumb = image::open(f.library.cover_path(keys[0].as_ref().unwrap())).unwrap();
    assert_eq!((thumb.width(), thumb.height()), (256, 256));
}

#[test]
fn broken_audio_is_reported_not_fatal() {
    let f = Fixture::new();
    fs::write(f.music("bad.flac"), "garbage").unwrap();
    song(&f.music("good.wav"), 8000, &[], None);
    let report = f.scan();
    assert_eq!((report.added, report.failed.len()), (1, 1));
}

#[test]
fn explicit_file_list_replaces_the_library() {
    let f = Fixture::new();
    song(&f.music("a.wav"), 8000, &[(ItemKey::TrackTitle, "A")], None);
    song(&f.music("b.wav"), 8000, &[(ItemKey::TrackTitle, "B")], None);
    let none = AtomicBool::new(false);
    f.library.scan_files(&[f.music("a.wav"), f.music("b.wav")], &none, &|_| {}).unwrap();
    assert_eq!(f.all(), ["A", "B"]);
    f.library.scan_files(&[f.music("b.wav")], &none, &|_| {}).unwrap();
    assert_eq!(f.all(), ["B"]);
}

#[test]
fn library_survives_reopening() {
    let f = Fixture::new();
    song(&f.music("a.wav"), 8000, &[(ItemKey::TrackTitle, "A")], None);
    f.scan();
    let again = Library::open(&f.dir.path().join("data")).unwrap();
    assert_eq!(again.track_ids(SortOrder::Title).unwrap().len(), 1);
}

#[test]
fn groups_tracks_into_albums_and_artists() {
    let f = Fixture::new();
    let add = |file: &str, title: &str, artist: &str, album: &str, track: &str| {
        let tags = [
            (ItemKey::TrackTitle, title),
            (ItemKey::TrackArtist, artist),
            (ItemKey::AlbumTitle, album),
            (ItemKey::TrackNumber, track),
        ];
        let tags: Vec<_> = tags.into_iter().filter(|(_, value)| !value.is_empty()).collect();
        song(&f.music(file), 8000, &tags, None);
    };
    // One album spread over two folders, with the artist spelled differently.
    add("abe/cd1/b.wav", "Second", "Abé", "Sea", "2");
    add("abe/cd1/a.wav", "First", "Abé", "Sea", "1");
    add("abe/cd2/c.wav", "Third", "abe", "Sea", "3");
    // A compilation that is not marked as one.
    add("mix/1.wav", "M1", "Abé", "Summer Mix", "1");
    add("mix/2.wav", "M2", "Zed", "Summer Mix", "2");
    // Two different albums with one name, in a folder of loose files.
    add("loose/1.wav", "L1", "Abé", "Greatest Hits", "1");
    add("loose/2.wav", "L2", "Zed", "Greatest Hits", "1");
    add("loose/3.wav", "L3", "", "", "");
    f.scan();

    let albums = f.library.albums().unwrap();
    let shown: Vec<_> = albums
        .iter()
        .map(|a| (a.title.as_str(), a.artist.as_deref(), f.titles(&a.track_ids).join(" ")))
        .collect();
    assert_eq!(
        shown,
        [
            ("Greatest Hits", Some("Abé"), "L1".into()),
            ("Greatest Hits", Some("Zed"), "L2".into()),
            ("Sea", Some("Abé"), "First Second Third".into()),
            ("Summer Mix", None, "M1 M2".into()),
        ]
    );
    let artists = f.library.artists().unwrap();
    let shown: Vec<_> =
        artists.iter().map(|a| (a.name.as_str(), a.album_count, f.titles(&a.track_ids).join(" "))).collect();
    assert_eq!(shown, [("Abé", 3, "L1 First Second Third M1".into()), ("Zed", 2, "L2 M2".to_string())]);
}
