//! Checks the spec's performance targets on 10,000 tracks: `cargo bench -p music_core --features stress`

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use music_core::{
    Library, Match, Queue, Rule, RuleGroup, SmartRules, SmartSort, SortOrder, TextField, TextOp, stress,
};

fn time<T>(what: &str, runs: u32, mut f: impl FnMut() -> T) -> T {
    let start = Instant::now();
    let mut result = f();
    for _ in 1..runs {
        result = f();
    }
    println!("{what:<44}{:>10.2} ms", start.elapsed().as_secs_f64() * 1000.0 / f64::from(runs));
    result
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::open(&dir.path().join("stress")).unwrap();
    time("build stress library", 1, || {
        stress::fill(&library, &dir.path().join("stress"), 10_000, &|_| {}).unwrap()
    });
    let ids = time("ids of all tracks", 20, || library.track_ids(SortOrder::Title).unwrap());
    time("one page of 100 tracks", 100, || library.tracks(&ids[5000..5100]).unwrap());
    time("all albums", 20, || library.albums().unwrap());
    time("all artists", 20, || library.artists().unwrap());
    for text in ["e", "mid", "the lunar", "émigré ocean"] {
        time(&format!("search {text:?}"), 20, || library.search(text).unwrap());
    }

    let text = |field, value: &str| Rule::Text { field, op: TextOp::Contains, value: value.into() };
    let rules = SmartRules {
        filter: RuleGroup {
            matches: Match::Any,
            rules: vec![text(TextField::Artist, "émigré"), text(TextField::Genre, "jazz")],
        },
        sort: SmartSort::MostPlayed,
        limit: None,
    };
    time("smart playlist, two text rules", 20, || library.smart_tracks(&rules).unwrap());
    let playlist =
        time("playlist of all tracks, create", 1, || library.create_playlist("All", &ids).unwrap());
    let items = time("playlist of all tracks, read", 20, || library.playlist_items(playlist).unwrap());
    time("playlist of all tracks, move one item", 20, || {
        library.move_playlist_items(playlist, &[items[9000].id], Some(items[10].id)).unwrap()
    });
    let queue = Queue { tracks: ids, ..Default::default() };
    time("queue of all tracks, save", 5, || library.save_queue(&queue).unwrap());
    time("queue of all tracks, load", 5, || library.load_queue().unwrap());

    // Real files, for scan speed. Small ones: this measures our overhead, not the disk.
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    let sample = dir.path().join("sample.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(&sample, spec).unwrap();
    (0..8000).for_each(|n| wav.write_sample(n as i16).unwrap());
    wav.finalize().unwrap();
    let short = fs::read(sample).unwrap();
    let paths: Vec<PathBuf> = (0..10_000).map(|i| music.join(format!("{i}.wav"))).collect();
    paths.iter().for_each(|p| fs::write(p, &short).unwrap());
    let library = Library::open(&dir.path().join("real")).unwrap();
    library.add_folder(&music).unwrap();
    let never = AtomicBool::new(false);
    let report = time("first scan, 10,000 files", 1, || library.scan(&never, &|_| {}).unwrap());
    assert_eq!(report.added, 10_000, "{:?}", report.failed.first());
    time("rescan, nothing changed", 3, || library.scan(&never, &|_| {}).unwrap());
}
