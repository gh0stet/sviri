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
