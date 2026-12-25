use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use music_core::{Library, SongTags, SortOrder, TagEdit, Wanted};
use music_lookup::{Error, Finder, Result, Trouble, Web};
use tempfile::TempDir;

const BOTH: Wanted = Wanted { info: true, lyrics: true };
const COVER: &[u8] = include_bytes!("cover.jpg");

/// Answers from a list. The first part of an address that fits counts.
#[derive(Default)]
struct Pages {
    pages: Mutex<HashMap<String, Vec<u8>>>,
    offline: AtomicBool,
    asked: Mutex<Vec<String>>,
}

struct Handle(Arc<Pages>);

impl Web for Handle {
    fn get(&self, url: &str) -> Result<Option<Vec<u8>>> {
        if self.0.offline.load(Ordering::Relaxed) {
            return Err(Error::Offline("musicbrainz.org".into()));
        }
        self.0.asked.lock().unwrap().push(url.to_owned());
        let pages = self.0.pages.lock().unwrap();
        Ok(pages.iter().find(|(part, _)| url.contains(part.as_str())).map(|(_, page)| page.clone()))
    }
}

struct Fixture {
    dir: TempDir,
    library: Arc<Library>,
    web: Arc<Pages>,
    finder: Finder,
}

impl Fixture {
    /// `files` are names below the library folder.
    fn new(files: &[&str]) -> Self {
        let dir = TempDir::new().unwrap();
        let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/tone.mp3");
        for file in files {
            let path = dir.path().join("Music").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::copy(&tone, path).unwrap();
        }
        let library = Arc::new(Library::open(&dir.path().join("data")).unwrap());
        library.add_folder(&dir.path().join("Music")).unwrap();
        library.scan(&AtomicBool::new(false), &|_| {}).unwrap();
        // The tone has tags of its own.
        for id in library.track_ids(SortOrder::Title).unwrap() {
            library.edit_tags(id, &everything_removed()).unwrap();
        }
        let web = Arc::new(Pages::default());
        let finder = Finder::new(library.clone(), Box::new(Handle(web.clone())), |_| {}).unwrap();
        Self { dir, library, web, finder }
    }

    fn page(&self, part: &str, page: impl Into<Vec<u8>>) {
        self.web.pages.lock().unwrap().insert(part.into(), page.into());
    }

    fn track(&self, name: &str) -> i64 {
        let tracks = self.library.tracks(&self.library.track_ids(SortOrder::Title).unwrap()).unwrap();
        tracks.iter().find(|t| t.path.ends_with(name)).unwrap().id
    }

    fn tags(&self, id: i64) -> SongTags {
        self.library.song_tags(id).unwrap()
    }

    fn look_up(&self, id: i64) {
        self.finder.look_up(&[id], BOTH);
        wait_until(|| {
            let progress = self.finder.progress();
            progress.done == progress.total
        });
    }

    fn fill(&self, id: i64) {
        let edit = self.library.begin_fill(id).unwrap().unwrap();
        self.library.edit_tags(id, &edit).unwrap();
        self.library.end_fill(id, true).unwrap();
    }

    fn undo(&self, id: i64) {
        self.library.edit_tags(id, &self.library.undo_fill(id).unwrap()).unwrap();
        self.library.end_undo_fill(id).unwrap();
    }

    fn seconds(&self, id: i64) -> f64 {
        self.library.tracks(&[id]).unwrap()[0].duration_ms as f64 / 1000.0
    }

    /// Everything about a song that all services know.
    fn with_song(files: &[&str]) -> Self {
        let f = Self::new(files);
        let id = f.library.track_ids(SortOrder::Title).unwrap()[0];
        f.page("musicbrainz.org", recording((f.seconds(id) * 1000.0) as u64));
        f.page("coverartarchive.org/release-group/group-album/", COVER);
        f.page("lrclib.net/api/get", lyrics("Клетва", "Сигнал", f.seconds(id)));
        f
    }
}

fn everything_removed() -> TagEdit {
    let empty = Some(String::new());
    TagEdit {
        title: empty.clone(),
        artist: empty.clone(),
        album: empty.clone(),
        album_artist: empty.clone(),
        genre: empty.clone(),
        lyrics: empty,
        year: Some(0),
        track_no: Some(0),
        disc_no: Some(0),
        cover: Some(Vec::new()),
    }
}

fn wait_until(condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// In the form of the real answers, see `tests/live.rs`.
fn recording(length: u64) -> String {
    let release = |title: &str, group: &str, date: &str, kinds: &str, number: &str| {
        format!(
            r#"{{"id":"r","title":"{title}","status":"Official","date":"{date}",
                "artist-credit":[{{"name":"Сигнал","artist":{{"id":"a","name":"Сигнал"}}}}],
                "release-group":{{"id":"{group}","title":"{title}","primary-type":"Album","secondary-types":[{kinds}]}},
                "media":[{{"position":1,"format":"CD","track":[{{"id":"t","number":"{number}","title":"Клетва"}}],"track-offset":0}}]}}"#
        )
    };
    let releases = [
        release("Златни хитове", "group-hits", "1979", r#""Compilation""#, "9"),
        release("Вечен кръг", "group-album", "1999-05-01", "", "4"),
        release("Вечен кръг", "group-album", "1980", "", "4"),
    ];
    format!(
        r#"{{"created":"x","count":1,"offset":0,"recordings":[{{"id":"m","score":100,"title":"Клетва","length":{length},
            "artist-credit":[{{"name":"Сигнал","artist":{{"id":"a","name":"Сигнал","sort-name":"Signal"}}}}],
            "first-release-date":"1979","releases":[{}]}}]}}"#,
        releases.join(",")
    )
}

fn lyrics(title: &str, artist: &str, seconds: f64) -> String {
    format!(
        r#"{{"id":1,"trackName":"{title}","artistName":"{artist}","albumName":"x","duration":{seconds},
            "instrumental":false,"plainLyrics":"Ред едно","syncedLyrics":"[00:00.50] Ред едно\n[00:01.00] Ред две"}}"#
    )
}

#[test]
fn a_song_without_tags_gets_all_of_them_and_loses_them_again() {
    let f = Fixture::with_song(&["03 - Signal_-_Kletva (Official Video).mp3"]);
    let id = f.track("Video).mp3");
    let before = f.tags(id);
    f.look_up(id);

    // The song is only changed once the user has agreed.
    assert_eq!(f.tags(id), before);
    let found = f.library.found_info().unwrap().remove(0);
    assert!(found.fill.sure);
    let cover = f.library.found_cover_path(found.fill.cover.as_ref().unwrap());
    assert_eq!(fs::read(cover).unwrap(), COVER);

    f.fill(id);
    let tags = f.tags(id);
    assert_eq!((tags.title.as_str(), tags.artist.as_str()), ("Клетва", "Сигнал"));
    // The first album, and not a collection that is older on paper.
    assert_eq!((tags.album.as_str(), tags.year, tags.track_no), ("Вечен кръг", Some(1980), Some(4)));
    assert_eq!(tags.cover.as_deref(), Some(COVER));
    assert_eq!(tags.lyrics, "[00:00.50] Ред едно\n[00:01.00] Ред две");
    assert_eq!(f.library.found_info().unwrap(), []);
    assert_eq!(f.library.filled_info().unwrap().len(), 1);

    f.undo(id);
    assert_eq!(f.tags(id), before);
    assert_eq!(f.library.filled_info().unwrap(), []);
}

#[test]
fn tags_that_are_there_stay() {
    let f = Fixture::with_song(&["x.mp3"]);
    let id = f.track("x.mp3");
    let own = TagEdit {
        title: Some("Kletva".into()),
        artist: Some("Signal".into()),
        album: Some("Moi izbor".into()),
        ..TagEdit::default()
    };
    f.library.edit_tags(id, &own).unwrap();
    f.look_up(id);
    f.fill(id);
    let tags = f.tags(id);
    assert_eq!((tags.title.as_str(), tags.artist.as_str()), ("Kletva", "Signal"));
    assert_eq!(tags.album, "Moi izbor");
    // Those would belong to another album.
    assert_eq!((tags.track_no, tags.cover), (None, None));
    assert_eq!(tags.year, Some(1979));
}

#[test]
fn what_the_user_has_changed_survives_fill_and_undo() {
    let f = Fixture::with_song(&["Signal - Kletva.mp3"]);
    let id = f.track("Kletva.mp3");
    f.look_up(id);
    // Between the search and the answer of the user.
    let year = |year| TagEdit { year: Some(year), ..TagEdit::default() };
    f.library.edit_tags(id, &year(2001)).unwrap();
    f.fill(id);
    assert_eq!(f.tags(id).year, Some(2001));
    // And between the fill and its undo.
    let title = TagEdit { title: Some("Mine".into()), ..TagEdit::default() };
    f.library.edit_tags(id, &title).unwrap();
    f.undo(id);
    let tags = f.tags(id);
    assert_eq!((tags.title.as_str(), tags.year, tags.artist.as_str()), ("Mine", Some(2001), ""));
}

#[test]
fn a_failed_edit_keeps_the_info_waiting() {
    let f = Fixture::with_song(&["Signal - Kletva.mp3"]);
    let id = f.track("Kletva.mp3");
    f.look_up(id);
    f.library.begin_fill(id).unwrap().unwrap();
    f.library.end_fill(id, false).unwrap();
    assert_eq!(f.library.found_info().unwrap().len(), 1);
    assert_eq!(f.library.filled_info().unwrap(), []);
    f.fill(id);
    assert_eq!(f.tags(id).title, "Клетва");
}

#[test]
fn doubtful_finds_are_marked() {
    let f = Fixture::with_song(&[
        "Signal - Kletva (Song of the year).mp3",
        "Kletva.mp3",
        "Signal - Kletva (Live).mp3",
        "Azis - Hop.mp3",
    ]);
    let names = ["year).mp3", "/Kletva.mp3", "(Live).mp3", "Hop.mp3"];
    let ids @ [subtitle, no_artist, live, other] = names.map(|name| f.track(name));
    for id in ids {
        f.look_up(id);
    }
    let found = f.library.found_info().unwrap();
    let sure = |id| found.iter().find(|f| f.track == id).map(|f| f.fill.sure);
    assert_eq!((sure(subtitle), sure(no_artist)), (Some(false), Some(false)));
    // Another recording and another song.
    assert_eq!((sure(live), sure(other)), (None, None));
}

/// Shaped like the answers of 2026-12-25 for a band that is known under several names.
#[test]
fn latin_file_names_find_songs_in_cyrillic() {
    let f = Fixture::new(&["Shturcite - Dve sledi.mp3", "Shturcite - Neshto drugo.mp3"]);
    let ids = ["sledi.mp3", "drugo.mp3"].map(|name| f.track(name));
    let nothing = r#"{"count":0,"offset":0,"recordings":[]}"#;
    let artist = r#""name":"Щурците","sort-name":"Shturtsite","aliases":[{"sort-name":"Shturcite","name":"Shturcite","locale":null}]"#;
    f.page("query=%2Brecording", nothing);
    f.page(
        "/artist?",
        format!(r#"{{"count":2,"artists":[{{"id":"other","name":"Others"}},{{"id":"band",{artist}}}]}}"#),
    );
    let length = (f.seconds(ids[0]) * 1000.0) as u64;
    let song = |title: &str| {
        format!(
            r#"{{"id":"m","title":"{title}","length":{length},"artist-credit":[{{"name":"Щурците","artist":{{"id":"band",{artist}}}}}]}}"#
        )
    };
    f.page(
        "arid%3Aband%29",
        format!(r#"{{"count":2,"recordings":[{},{}]}}"#, song("Лудият"), song("Две следи")),
    );
    for id in ids {
        f.look_up(id);
    }
    let found = f.library.found_info().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].track, found[0].fill.title.as_deref()), (ids[0], Some("Две следи")));
    assert!(found[0].fill.sure);
    // The band is asked for once.
    let asked = f.web.asked.lock().unwrap();
    assert_eq!(asked.iter().filter(|url| url.contains("/artist?")).count(), 1);
}

#[test]
fn the_whole_library_is_looked_through_once() {
    let f = Fixture::with_song(&["Signal - Kletva.mp3", "Сигнал/Вечен кръг/04 Клетва.mp3", "zzz.mp3"]);
    f.finder.look_through_library(Some(BOTH));
    let left = || f.library.left_to_look_up(BOTH).unwrap();
    wait_until(|| left() == 0);
    assert_eq!(f.library.found_info().unwrap().len(), 2);

    // Without a wish for lyrics, nobody is asked for them.
    let info = Wanted { info: true, lyrics: false };
    assert_eq!(f.library.next_to_look_up(info, 0).unwrap(), None);
    // What the user does not want does not come back.
    let id = f.track("Kletva.mp3");
    f.library.dismiss_found(&[id]).unwrap();
    assert_eq!(f.library.next_to_look_up(BOTH, 0).unwrap(), None);
    assert_eq!(f.library.found_info().unwrap().len(), 1);
}

#[test]
fn only_what_is_wanted_is_asked_for() {
    let f = Fixture::with_song(&["Signal - Kletva.mp3"]);
    f.finder.look_up(&[f.track("Kletva.mp3")], Wanted { info: true, lyrics: false });
    wait_until(|| f.finder.progress().done == 1);
    let asked = f.web.asked.lock().unwrap();
    assert!(!asked.is_empty() && asked.iter().all(|url| !url.contains("lrclib")));
    // Not even the name of a folder on this computer leaves it.
    let home = f.dir.path().file_name().unwrap().to_string_lossy().into_owned();
    assert!(asked.iter().all(|url| !url.contains(&home)));
}

#[test]
fn without_a_connection_it_stops_and_says_so() {
    let f = Fixture::with_song(&["Signal - Kletva.mp3", "b.mp3"]);
    f.web.offline.store(true, Ordering::Relaxed);
    let ids = f.library.track_ids(SortOrder::Title).unwrap();
    f.finder.look_up(&ids, BOTH);
    wait_until(|| f.finder.progress().trouble.is_some());
    let progress = f.finder.progress();
    assert_eq!(progress.trouble, Some(Trouble::Offline("musicbrainz.org".into())));
    assert_eq!((progress.done, progress.total), (0, 0));
    // The songs do not count as looked up.
    assert_eq!(f.library.left_to_look_up(BOTH).unwrap(), 2);
    f.web.offline.store(false, Ordering::Relaxed);
    f.look_up(f.track("Kletva.mp3"));
    assert_eq!(f.library.found_info().unwrap().len(), 1);
}
