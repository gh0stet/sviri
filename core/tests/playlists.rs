use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use lofty::config::WriteOptions;
use lofty::tag::{ItemKey, Tag, TagExt, TagType};
use music_core::{
    DateField, DateOp, Error, Library, Match, MixFilter, NumberField, NumberOp, Queue, Repeat, Rule,
    RuleGroup, SmartRules, SmartSort, SortOrder, TextField, TextOp, TrackStats, counts_as_play,
};
use rusqlite::Connection;
use tempfile::TempDir;

const DAY_MS: i64 = 86_400_000;

struct Fixture {
    dir: TempDir,
    library: Library,
}

impl Fixture {
    /// A library with one track per title, sorted by title.
    fn new(titles: &[&str]) -> (Self, Vec<i64>) {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("music")).unwrap();
        let library = Library::open(&dir.path().join("data")).unwrap();
        library.add_folder(&dir.path().join("music")).unwrap();
        let f = Self { dir, library };
        titles.iter().for_each(|t| f.song(t, &[]));
        f.scan();
        let ids = f.library.track_ids(SortOrder::Title).unwrap();
        (f, ids)
    }

    fn file(&self, title: &str) -> PathBuf {
        self.dir.path().join("music").join(format!("{title}.wav"))
    }

    fn song(&self, title: &str, tags: &[(ItemKey, &str)]) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(self.file(title), spec).unwrap();
        (0..8000).for_each(|n| wav.write_sample(n as i16).unwrap());
        wav.finalize().unwrap();
        let mut tag = Tag::new(TagType::Id3v2);
        assert!(tag.insert_text(ItemKey::TrackTitle, title.into()));
        for (key, value) in tags {
            assert!(tag.insert_text(*key, value.to_string()));
        }
        tag.save_to_path(self.file(title), WriteOptions::default()).unwrap();
    }

    fn scan(&self) {
        let report = self.library.scan(&AtomicBool::new(false), &|_| {}).unwrap();
        assert!(report.failed.is_empty(), "{:?}", report.failed);
    }

    fn hide(&self, title: &str) {
        fs::rename(self.file(title), self.dir.path().join("hidden")).unwrap();
        self.scan();
    }

    fn unhide(&self, title: &str) {
        fs::rename(self.dir.path().join("hidden"), self.file(title)).unwrap();
        self.scan();
    }

    fn titles(&self, ids: &[i64]) -> String {
        let titles: Vec<_> = self.library.tracks(ids).unwrap().into_iter().map(|t| t.title).collect();
        titles.join(" ")
    }

    fn playlist(&self, id: i64) -> String {
        self.titles(&self.library.playlist_tracks(id).unwrap())
    }

    fn items(&self, playlist: i64) -> Vec<i64> {
        self.library.playlist_items(playlist).unwrap().iter().map(|i| i.id).collect()
    }

    fn smart(&self, matches: Match, rules: Vec<Rule>) -> String {
        let rules = SmartRules { filter: RuleGroup { matches, rules }, ..Default::default() };
        self.titles(&self.library.smart_tracks(&rules).unwrap())
    }

    fn sorted(&self, sort: SmartSort, limit: Option<u32>) -> String {
        let rules = SmartRules { sort, limit, ..Default::default() };
        self.titles(&self.library.smart_tracks(&rules).unwrap())
    }

    fn raw(&self) -> Connection {
        Connection::open(self.dir.path().join("data/library.db")).unwrap()
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

fn text(field: TextField, op: TextOp, value: &str) -> Rule {
    Rule::Text { field, op, value: value.into() }
}

fn number(field: NumberField, op: NumberOp, value: i64) -> Rule {
    Rule::Number { field, op, value }
}

#[test]
fn playlist_is_created_renamed_deleted_and_restored() {
    let (f, t) = Fixture::new(&["A", "B"]);
    let road = f.library.create_playlist(" Road trip ", &[t[1], t[0], t[1]]).unwrap();
    let gym = f.library.create_playlist("élan", &[]).unwrap();
    assert_eq!(f.playlist(road), "B A B", "the same track can appear twice");

    let names = || f.library.playlists().unwrap().into_iter().map(|p| p.name).collect::<Vec<_>>();
    assert_eq!(names(), ["élan", "Road trip"]);
    f.library.rename_playlist(gym, "Zen").unwrap();
    assert_eq!(names(), ["Road trip", "Zen"]);
    assert!(matches!(f.library.rename_playlist(gym, "  "), Err(Error::Invalid(_))));

    f.library.delete_playlist(road).unwrap();
    assert_eq!(names(), ["Zen"]);
    assert!(matches!(f.library.playlist_tracks(road), Err(Error::NotFound)));
    assert!(matches!(f.library.add_to_playlist(road, &t, None), Err(Error::NotFound)));
    f.library.restore_playlist(road).unwrap();
    assert_eq!(f.playlist(road), "B A B");
}

#[test]
fn playlist_items_are_inserted_moved_and_removed() {
    let (f, t) = Fixture::new(&["A", "B", "C", "D", "E"]);
    let p = f.library.create_playlist("P", &t[..3]).unwrap();
    let i = f.items(p);

    let new = f.library.add_to_playlist(p, &t[3..], Some(i[1])).unwrap();
    assert_eq!(f.playlist(p), "A D E B C");
    f.library.move_playlist_items(p, &[i[0]], None).unwrap();
    assert_eq!(f.playlist(p), "D E B C A");
    f.library.move_playlist_items(p, &[i[0], new[1]], Some(new[0])).unwrap();
    assert_eq!(f.playlist(p), "E A D B C", "a selection keeps its order");
    f.library.move_playlist_items(p, &[new[0], i[1]], Some(i[1])).unwrap();
    assert_eq!(f.playlist(p), "E A D B C", "dropping a selection on itself changes nothing");

    f.library.remove_playlist_items(&[i[0], i[1]]).unwrap();
    assert_eq!(f.playlist(p), "E D C");
    f.library.restore_playlist_items(&[i[0], i[1]]).unwrap();
    assert_eq!(f.playlist(p), "E A D B C");
    assert!(matches!(f.library.move_playlist_items(p, &[i[0]], Some(999)), Err(Error::NotFound)));
}

#[test]
fn inserting_at_one_spot_never_runs_out_of_room() {
    let (f, t) = Fixture::new(&["A", "B", "C"]);
    let p = f.library.create_playlist("P", &t[..2]).unwrap();
    let last = f.items(p)[1];
    let mut expected = vec![f.items(p)[0]];
    for _ in 0..200 {
        expected.extend(f.library.add_to_playlist(p, &t[2..], Some(last)).unwrap());
    }
    expected.push(last);
    assert_eq!(f.items(p), expected);
}

#[test]
fn missing_track_keeps_its_place_in_a_playlist() {
    let (f, t) = Fixture::new(&["A", "B", "C"]);
    let p = f.library.create_playlist("P", &t).unwrap();
    let i = f.items(p);
    f.hide("B");
    assert_eq!(f.playlist(p), "A C");
    f.library.move_playlist_items(p, &[i[0]], None).unwrap();
    f.unhide("B");
    assert_eq!(f.playlist(p), "B C A");
}

#[test]
fn ratings_are_set_changed_and_cleared() {
    let (f, t) = Fixture::new(&["A", "B"]);
    let ratings = || f.library.track_stats(&t).unwrap().iter().map(|s| s.rating).collect::<Vec<_>>();
    f.library.set_rating(&t, Some(4)).unwrap();
    f.library.set_rating(&t[..1], None).unwrap();
    assert_eq!(ratings(), [None, Some(4)]);
    assert!(f.library.set_rating(&t, Some(6)).is_err());
    assert!(f.library.set_rating(&t, Some(0)).is_err());

    // A change made after the clock was set back must still count as the newest.
    let future = now_ms() + DAY_MS;
    let raw = f.raw();
    raw.execute("UPDATE track_stats SET rating_at = ?1", [future]).unwrap();
    f.library.set_rating(&t, Some(2)).unwrap();
    let at: i64 = raw.query_row("SELECT min(rating_at) FROM track_stats", [], |r| r.get(0)).unwrap();
    assert_eq!(at, future + 1);
}

#[test]
fn plays_are_counted_and_merge_without_double_counting() {
    let (f, t) = Fixture::new(&["A", "B"]);
    f.library.record_play(t[0], 2000).unwrap();
    f.library.record_play(t[0], 1000).unwrap();
    f.library.set_rating(&t[..1], Some(5)).unwrap();
    let stats = |i: usize| f.library.track_stats(&t).unwrap()[i];
    assert_eq!(stats(0), TrackStats { rating: Some(5), play_count: 2, last_played_at: Some(2000) });
    assert_eq!(stats(1), TrackStats::default());

    // What a sync does: the same plays arrive twice, for tracks with and without stats.
    let raw = f.raw();
    for _ in 0..2 {
        raw.execute("INSERT OR IGNORE INTO plays VALUES (x'01', ?1, 3000), (x'02', ?2, 500)", [t[0], t[1]])
            .unwrap();
    }
    assert_eq!(stats(0), TrackStats { rating: Some(5), play_count: 3, last_played_at: Some(3000) });
    assert_eq!(stats(1), TrackStats { rating: None, play_count: 1, last_played_at: Some(500) });
}

#[test]
fn half_a_track_or_four_minutes_is_a_play() {
    assert!(!counts_as_play(89_000, 180_000));
    assert!(counts_as_play(90_000, 180_000));
    assert!(counts_as_play(240_000, 3_600_000));
    assert!(!counts_as_play(0, 0));
}

#[test]
fn queue_survives_a_restart() {
    let (f, t) = Fixture::new(&["A", "B", "C"]);
    assert_eq!(f.library.load_queue().unwrap(), None);
    let mut queue = Queue {
        tracks: vec![t[0], t[1], t[0], t[2]],
        shuffle: Some(vec![2, 0, 3, 1]),
        current: 3,
        position_ms: 1500,
        repeat: Repeat::All,
        autoplay: vec![t[1], t[2]],
        source: "Album".into(),
        mix: true,
    };
    f.library.save_queue(&queue).unwrap();
    f.library.save_queue_position(1, 700).unwrap();
    f.library.save_queue_position(99, 1).unwrap();
    (queue.current, queue.position_ms) = (1, 700);
    let reopened = Library::open(&f.dir.path().join("data")).unwrap();
    assert_eq!(reopened.load_queue().unwrap(), Some(queue.clone()));

    for shuffle in [vec![0, 1, 2], vec![0, 1, 2, 2], vec![0, 1, 2, 4]] {
        assert!(f.library.save_queue(&Queue { shuffle: Some(shuffle), ..queue.clone() }).is_err());
    }
    assert!(f.library.save_queue(&Queue { current: 4, ..queue.clone() }).is_err());
    assert_eq!(f.library.load_queue().unwrap(), Some(queue), "a refused queue replaces nothing");
    f.library.save_queue(&Queue::default()).unwrap();
    assert_eq!(f.library.load_queue().unwrap(), None);
}

#[test]
fn queue_skips_missing_tracks_in_play_order() {
    let (f, t) = Fixture::new(&["A", "B", "C", "D"]);
    // Plays D, B, A, C and is at B.
    let queue = Queue {
        tracks: t.clone(),
        shuffle: Some(vec![3, 1, 0, 2]),
        current: 1,
        position_ms: 500,
        autoplay: vec![t[1], t[0]],
        ..Default::default()
    };
    f.library.save_queue(&queue).unwrap();
    f.hide("B");
    let expected = Queue {
        tracks: vec![t[0], t[2], t[3]],
        shuffle: Some(vec![2, 0, 1]),
        autoplay: vec![t[0]],
        ..Default::default()
    };
    assert_eq!(f.library.load_queue().unwrap(), Some(expected.clone()));
    // Indexes from the loaded queue are valid from here on.
    f.library.save_queue_position(2, 90).unwrap();
    assert_eq!(f.library.load_queue().unwrap(), Some(Queue { current: 2, position_ms: 90, ..expected }));
}

#[test]
fn smart_text_rules_ignore_case_and_accents() {
    let (f, _) = Fixture::new(&[]);
    f.song("A", &[(ItemKey::TrackArtist, "Björk"), (ItemKey::Genre, "Art Pop")]);
    f.song("B", &[(ItemKey::TrackArtist, "BJORK & Co"), (ItemKey::Genre, "Pop")]);
    f.song("C", &[(ItemKey::TrackArtist, "Щурците")]);
    f.scan();
    let one = |field, op, value| f.smart(Match::All, vec![text(field, op, value)]);
    use {TextField::*, TextOp::*};
    assert_eq!(one(Artist, Is, "björk"), "A");
    assert_eq!(one(Artist, IsNot, "bjork"), "B C");
    assert_eq!(one(Artist, StartsWith, "bjö"), "A B");
    assert_eq!(one(Artist, Contains, "ЩУР"), "C");
    assert_eq!(one(Genre, Contains, "pop"), "A B");
    assert_eq!(one(Genre, DoesNotContain, "art"), "B C");
    assert_eq!(one(Genre, Is, ""), "C");
    assert_eq!(one(Path, Contains, "b.wav"), "B");
    assert_eq!(one(Title, Is, "' OR 1 --"), "", "values are never SQL");
}

#[test]
fn smart_rules_combine_numbers_dates_and_groups() {
    let (f, _) = Fixture::new(&[]);
    f.song("A", &[(ItemKey::RecordingDate, "1999")]);
    f.song("B", &[(ItemKey::RecordingDate, "2010")]);
    f.song("C", &[]);
    f.scan();
    let t = f.library.track_ids(SortOrder::Title).unwrap();
    f.library.set_rating(&t[1..2], Some(5)).unwrap();
    f.library.record_play(t[0], now_ms() - 40 * DAY_MS).unwrap();
    f.library.record_play(t[1], now_ms() - DAY_MS).unwrap();
    let one = |rule| f.smart(Match::All, vec![rule]);
    let year = |op, value| number(NumberField::Year, op, value);
    let played = |op| Rule::Date { field: DateField::LastPlayed, op, days: 30 };

    assert_eq!(one(year(NumberOp::AtMost, 2000)), "A");
    assert_eq!(one(year(NumberOp::AtLeast, 2000)), "B");
    assert_eq!(one(year(NumberOp::IsNot, 1999)), "B C");
    assert_eq!(one(number(NumberField::Rating, NumberOp::Is, 0)), "A C");
    assert_eq!(one(number(NumberField::PlayCount, NumberOp::Is, 0)), "C");
    assert_eq!(one(number(NumberField::DurationMs, NumberOp::AtLeast, 1000)), "A B C");
    assert_eq!(one(played(DateOp::InLastDays)), "B");
    assert_eq!(one(played(DateOp::NotInLastDays)), "A C");
    assert_eq!(one(Rule::Date { field: DateField::Added, op: DateOp::InLastDays, days: 1 }), "A B C");

    // rated 5, or (from before 2000 and not played lately)
    let old = Rule::Group(RuleGroup {
        matches: Match::All,
        rules: vec![year(NumberOp::AtMost, 2000), played(DateOp::NotInLastDays)],
    });
    assert_eq!(f.smart(Match::Any, vec![number(NumberField::Rating, NumberOp::Is, 5), old]), "A B");
}

#[test]
fn smart_sort_and_limit() {
    let (f, t) = Fixture::new(&["A", "B", "C"]);
    f.library.record_play(t[1], 1000).unwrap();
    f.library.record_play(t[1], 2000).unwrap();
    f.library.record_play(t[2], 3000).unwrap();
    f.library.set_rating(&t[2..], Some(3)).unwrap();
    assert_eq!(f.sorted(SmartSort::Title, None), "A B C");
    assert_eq!(f.sorted(SmartSort::Artist, None), "A B C");
    assert_eq!(f.sorted(SmartSort::Album, None), "A B C");
    assert_eq!(f.sorted(SmartSort::RecentlyAdded, Some(9)).len(), 5);
    assert_eq!(f.sorted(SmartSort::MostPlayed, Some(2)), "B C");
    assert_eq!(f.sorted(SmartSort::RecentlyPlayed, None), "C B A");
    assert_eq!(f.sorted(SmartSort::LeastRecentlyPlayed, None), "A B C");
    assert_eq!(f.sorted(SmartSort::HighestRated, None), "C B A");
    assert_eq!(f.sorted(SmartSort::Random, Some(2)).len(), 3);
    f.hide("B");
    assert_eq!(f.sorted(SmartSort::MostPlayed, None), "C A");
}

#[test]
fn smart_playlist_stays_up_to_date() {
    let (f, t) = Fixture::new(&["A", "B"]);
    let best = SmartRules {
        filter: RuleGroup {
            matches: Match::All,
            rules: vec![number(NumberField::Rating, NumberOp::AtLeast, 4)],
        },
        ..Default::default()
    };
    let p = f.library.create_smart_playlist("Best", &best).unwrap();
    assert!(f.library.playlists().unwrap()[0].smart);
    assert_eq!(f.library.smart_rules(p).unwrap(), Some(best));
    assert_eq!(f.playlist(p), "");
    f.library.set_rating(&t[1..], Some(4)).unwrap();
    assert_eq!(f.playlist(p), "B");
    f.library.set_smart_rules(p, &SmartRules::default()).unwrap();
    assert_eq!(f.playlist(p), "A B");

    assert!(matches!(f.library.add_to_playlist(p, &t, None), Err(Error::Invalid(_))));
    let manual = f.library.create_playlist("Manual", &t).unwrap();
    assert_eq!(f.library.smart_rules(manual).unwrap(), None);
    assert!(f.library.set_smart_rules(manual, &SmartRules::default()).is_err());

    // Rules synced from a newer app break that one playlist, not the list of playlists.
    f.raw().execute("UPDATE playlists SET rules = '{\"new\":1}' WHERE id = ?1", [p]).unwrap();
    assert_eq!(f.library.playlists().unwrap().len(), 2);
    assert!(matches!(f.library.playlist_tracks(p), Err(Error::UnsupportedRules)));
}

#[test]
fn a_mix_prefers_what_fits_and_leaves_out_what_the_user_dislikes() {
    let (f, _) = Fixture::new(&[]);
    let folk = [(ItemKey::TrackArtist, "Nina"), (ItemKey::Genre, "Folk; Acoustic")];
    let metal = [(ItemKey::TrackArtist, "Doom"), (ItemKey::Genre, "Metal")];
    for i in 0..20 {
        f.song(&format!("F{i:02}"), &folk);
        f.song(&format!("M{i:02}"), &metal);
    }
    f.scan();
    let ids = f.library.track_ids(SortOrder::Title).unwrap();
    let (folk, metal) = ids.split_at(20);
    f.library.set_rating(&folk[1..3], Some(2)).unwrap();
    f.library.set_rating(&metal[..2], Some(5)).unwrap();
    let excluded = [folk[0], folk[3]].into();
    let mut fitting = 0;
    for _ in 0..50 {
        let mix = f.library.mix(&folk[..1], &excluded, MixFilter::All, 5).unwrap();
        assert_eq!(mix.len(), 5);
        assert!(mix.iter().all(|id| !folk[..4].contains(id)));
        fitting += mix.iter().filter(|id| folk.contains(id)).count();
    }
    // Two in a row by the same artist are the most, so that some of the others come in between.
    assert!((150..=220).contains(&fitting), "{fitting} of 250");

    let mix = |filter| f.library.mix(&folk[..1], &excluded, filter, 100).unwrap();
    let mut similar = mix(MixFilter::Similar);
    similar.sort();
    assert_eq!(similar, folk[4..]);
    let mut favourites = mix(MixFilter::Favourites);
    favourites.sort();
    assert_eq!(favourites, metal[..2]);
    assert_eq!(f.library.mix_topic(folk[0]).unwrap().as_deref(), Some("Folk"));
}

#[test]
fn songs_without_tags_are_mixed_by_folder_and_playlist() {
    let (f, _) = Fixture::new(&["A", "B", "C"]);
    let other = f.dir.path().join("music").join("other");
    fs::create_dir(&other).unwrap();
    for i in 0..10 {
        fs::copy(f.file("A"), other.join(format!("X{i}.wav"))).unwrap();
    }
    f.scan();
    let id = |path: PathBuf| f.library.track_at(path.to_str().unwrap()).unwrap().unwrap().id;
    let (a, b, c, x) = (id(f.file("A")), id(f.file("B")), id(f.file("C")), id(other.join("X3.wav")));
    let first_two = |f: &Fixture| {
        let mut counts = std::collections::HashMap::<i64, u32>::new();
        for _ in 0..100 {
            let mix = f.library.mix(&[a], &[a].into(), MixFilter::All, 2).unwrap();
            mix.iter().for_each(|id| *counts.entry(*id).or_default() += 1);
        }
        counts
    };
    let counts = first_two(&f);
    assert!(counts[&b] > 80 && counts[&c] > 80, "{counts:?}");
    f.library.create_playlist("Mine", &[a, x]).unwrap();
    // About 18 times in 100, and practically never without the playlist.
    assert!(first_two(&f)[&x] > 3);
    assert_eq!(f.library.mix_topic(a).unwrap().as_deref(), Some("music"));
    assert_eq!(f.library.mix(&[999], &[].into(), MixFilter::All, 2).unwrap(), [0i64; 0]);
}
