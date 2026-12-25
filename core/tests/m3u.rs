use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use music_core::{Library, PlaylistImport, SmartRules};
use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
    library: Library,
}

impl Fixture {
    /// Songs without tags, so the title is the file name. Each lasts `seconds`.
    fn new(songs: &[(&str, u32)]) -> Self {
        let dir = TempDir::new().unwrap();
        let library = Library::open(&dir.path().join("data")).unwrap();
        let f = Self { dir, library };
        for (name, seconds) in songs {
            let path = f.music().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 100,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut wav = hound::WavWriter::create(path, spec).unwrap();
            (0..seconds * 100).for_each(|n| wav.write_sample(n as i16).unwrap());
            wav.finalize().unwrap();
        }
        f.library.add_folder(&f.music()).unwrap();
        let report = f.library.scan(&AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(report.added, songs.len(), "{:?}", report.failed);
        f
    }

    fn music(&self) -> PathBuf {
        self.dir.path().join("music")
    }

    fn import(&self, file: &Path, content: impl AsRef<[u8]>) -> PlaylistImport {
        fs::write(file, content).unwrap();
        self.library.import_playlist(file).unwrap()
    }

    /// Imports a file that lies outside the music folder and returns the paths it found.
    fn found(&self, content: impl AsRef<[u8]>) -> Vec<String> {
        let import = self.import(&self.dir.path().join("list.m3u"), content);
        import.playlist.map(|p| self.paths(p)).unwrap_or_default()
    }

    /// Paths in a playlist, relative to the music folder.
    fn paths(&self, playlist: i64) -> Vec<String> {
        let tracks = self.library.tracks(&self.library.playlist_tracks(playlist).unwrap()).unwrap();
        let relative = |p: &str| {
            let parts = Path::new(p).strip_prefix(self.music()).unwrap().iter();
            parts.map(|c| c.to_str().unwrap()).collect::<Vec<_>>().join("/")
        };
        tracks.iter().map(|t| relative(&t.path)).collect()
    }
}

#[test]
fn exported_playlist_can_be_moved_and_imported() {
    let f = Fixture::new(&[("rock/Élan.wav", 2), ("#1.wav", 1)]);
    let ids: Vec<i64> = f.library.track_ids(Default::default()).unwrap();
    let playlist = f.library.create_playlist("Road\ntrip", &[ids[0], ids[1], ids[0]]).unwrap();
    let paths = f.paths(playlist);

    let inside = f.music().join("list.m3u8");
    f.library.export_playlist(playlist, &inside).unwrap();
    let text = fs::read_to_string(&inside).unwrap();
    assert!(text.starts_with("#EXTM3U\n#PLAYLIST:Road trip\n#EXTINF:"), "{text}");
    assert!(text.contains("#EXTINF:2,Élan\nrock/Élan.wav\n"), "{text}");
    assert!(text.contains("\n./#1.wav\n"), "{text}");

    let outside = f.dir.path().join("elsewhere.m3u8");
    f.library.export_playlist(playlist, &outside).unwrap();
    for file in [inside, outside] {
        let import = f.library.import_playlist(&file).unwrap();
        assert_eq!((import.added, import.not_found.len()), (3, 0));
        assert_eq!(f.paths(import.playlist.unwrap()), paths);
    }
    assert_eq!(f.library.playlists().unwrap().last().unwrap().name, "Road trip");

    let smart = f.library.create_smart_playlist("Everything", &SmartRules::default()).unwrap();
    let file = f.dir.path().join("smart.m3u8");
    f.library.export_playlist(smart, &file).unwrap();
    assert_eq!(f.library.import_playlist(&file).unwrap().added, 2);
}

#[test]
fn finds_songs_from_other_computers_and_layouts() {
    let f = Fixture::new(&[("rock/A/01.wav", 1), ("rock/B/01.wav", 1), ("jazz/My Song.wav", 1)]);
    assert_eq!(f.found("D:\\Old Music\\B\\01.wav\r\n"), ["rock/B/01.wav"]);
    assert_eq!(f.found("music/jazz/../ROCK/a/01.WAV"), ["rock/A/01.wav"]);
    assert_eq!(f.found("file:///home/x/jazz/My%20Song.wav"), ["jazz/My Song.wav"]);
    assert_eq!(f.found("file://localhost/jazz/My%20Song.wav"), ["jazz/My Song.wav"]);
    assert_eq!(f.found("\u{feff}#EXTM3U\n#EXTINF:-1,x\nmy song.wav"), ["jazz/My Song.wav"]);
}

#[test]
fn reports_what_it_is_not_sure_about() {
    let f = Fixture::new(&[("A/01.wav", 1), ("B/01.wav", 1), ("C/02.wav", 1)]);
    let list = "/x/01.wav\n#EXTINF:200,Other song\n/x/02.wav\nhttp://radio.example/C/02.wav\nC/03.wav\n";
    let file = f.dir.path().join("list.m3u");
    let import = f.import(&file, list);
    assert_eq!((import.playlist, import.added), (None, 0));
    assert_eq!(import.not_found, ["/x/01.wav", "/x/02.wav", "http://radio.example/C/02.wav", "C/03.wav"]);
    assert!(f.library.playlists().unwrap().is_empty(), "no empty playlist is left behind");

    // The exact path wins, even if the duration in the file is wrong.
    let import = f.import(&file, "#EXTINF:200,x\nmusic/C/02.wav\nnope.wav\n");
    assert_eq!((import.added, import.not_found), (1, vec!["nope.wav".to_owned()]));
    assert_eq!(f.library.playlists().unwrap()[0].name, "list");
}

#[test]
fn reads_old_files_in_western_and_cyrillic_encodings() {
    let f = Fixture::new(&[("Café.wav", 1), ("Песен.wav", 1)]);
    assert_eq!(f.found(b"music\\Caf\xE9.wav\r\n"), ["Café.wav"]);
    assert_eq!(f.found(b"music\\\xCF\xE5\xF1\xE5\xED.wav\r\n"), ["Песен.wav"]);
}
