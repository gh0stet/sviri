use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use music_core::{FolderWatcher, Library, ScanReport, SortOrder, WatchTiming};
use tempfile::TempDir;

const TIMING: WatchTiming = WatchTiming {
    quiet: Duration::from_millis(200),
    at_most: Duration::from_secs(5),
    recheck: Duration::from_millis(300),
};

fn song(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(path, spec).unwrap();
    (0..800).for_each(|n| wav.write_sample(n as i16).unwrap());
    wav.finalize().unwrap();
}

fn start(dir: &TempDir) -> (Arc<Library>, FolderWatcher, Receiver<ScanReport>) {
    let library = Arc::new(Library::open(&dir.path().join("data")).unwrap());
    library.add_folder(&dir.path().join("music")).unwrap();
    let (send, scans) = channel();
    let watcher = library.watch(TIMING, move |r| send.send(r.unwrap()).unwrap()).unwrap();
    (library, watcher, scans)
}

fn wait_for_tracks(library: &Library, scans: &Receiver<ScanReport>, count: usize) {
    while library.track_ids(SortOrder::Title).unwrap().len() != count {
        scans.recv_timeout(Duration::from_secs(10)).expect("a change must cause a scan");
    }
}

#[test]
fn follows_new_and_deleted_files_and_then_goes_quiet() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    let (library, _watcher, scans) = start(&dir);

    fs::create_dir(music.join("album")).unwrap();
    (0..20).for_each(|i| song(&music.join(format!("album/{i}.wav"))));
    wait_for_tracks(&library, &scans, 20);
    fs::remove_file(music.join("album/3.wav")).unwrap();
    wait_for_tracks(&library, &scans, 19);

    // Scanning must not trigger itself. One late scan is fine, a stream of them is not.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(scans.try_iter().count() <= 1);
}

#[test]
fn picks_up_a_drive_that_is_plugged_in_later() {
    let dir = TempDir::new().unwrap();
    let (library, _watcher, scans) = start(&dir);

    let staged = dir.path().join("staged");
    fs::create_dir(&staged).unwrap();
    song(&staged.join("a.wav"));
    fs::rename(&staged, dir.path().join("music")).unwrap();
    wait_for_tracks(&library, &scans, 1);
}

#[test]
fn other_files_do_not_cause_a_scan() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    let (library, _watcher, scans) = start(&dir);
    song(&music.join("a.wav"));
    wait_for_tracks(&library, &scans, 1);
    std::thread::sleep(Duration::from_millis(1000));
    scans.try_iter().for_each(drop);

    for i in 0..10 {
        fs::write(music.join(format!("{i}.tmp")), "x").unwrap();
        fs::remove_file(music.join(format!("{i}.tmp"))).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(scans.try_iter().count(), 0);

    // A folder that takes its songs along does.
    fs::create_dir(music.join("Vol.1")).unwrap();
    song(&music.join("Vol.1/b.wav"));
    wait_for_tracks(&library, &scans, 2);
    fs::rename(music.join("Vol.1"), dir.path().join("Vol.1")).unwrap();
    wait_for_tracks(&library, &scans, 1);
}

#[test]
fn a_stopped_scan_does_not_start_again_on_its_own() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    let (library, _watcher, scans) = start(&dir);
    library.stop_scan();
    song(&music.join("a.wav"));
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(scans.try_iter().count(), 0);
    library.scan(&std::sync::atomic::AtomicBool::new(false), &|_| {}).unwrap();
    song(&music.join("b.wav"));
    wait_for_tracks(&library, &scans, 2);
}

#[test]
fn notices_a_drive_that_is_pulled_out_right_after_the_first_scan() {
    let dir = TempDir::new().unwrap();
    let (library, _watcher, scans) = start(&dir);
    let stick = dir.path().join("stick");
    fs::create_dir(&stick).unwrap();
    song(&stick.join("a.wav"));
    library.add_folder(&stick).unwrap();
    library.scan(&std::sync::atomic::AtomicBool::new(false), &|_| {}).unwrap();
    fs::rename(&stick, dir.path().join("away")).unwrap();
    let is_gone = |report: &ScanReport| report.unavailable.iter().any(|folder| folder.ends_with("stick"));
    while !is_gone(&scans.recv_timeout(Duration::from_secs(10)).unwrap()) {}
    assert_eq!(library.track_ids(SortOrder::Title).unwrap().len(), 1);
}
