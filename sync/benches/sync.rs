//! Speed of sync with 10,000 tracks, each with its own cover. Both ends run on this computer, so
//! this measures the code and not the Wi-Fi.
//!
//! `cargo bench -p music_sync --features stress`

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use music_core::{Library, SortOrder};
use music_sync::{Client, Server};

const TRACKS: usize = 10_000;
const DOWNLOADS: usize = 100;

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str| Arc::new(Library::open(&dir.path().join(name)).unwrap());
    let (desktop, phone) = (open("desktop"), open("phone"));
    music_core::stress::fill(&desktop, dir.path(), TRACKS, &|_| {}).unwrap();
    let server = Server::start(desktop, &dir.path().join("server"), "Desk", |_| {}).unwrap();
    let code = server.new_pairing_code().unwrap().text;
    let path = |name: &str| dir.path().join(name);

    let client = time("pair", || {
        Client::pair(phone.clone(), &path("client"), &path("downloads"), &code, "Phone").unwrap()
    });
    time("first sync, 10,000 tracks and covers", || client.sync().unwrap());
    time("sync with nothing new", || client.sync().unwrap());
    let ids = phone.track_ids(SortOrder::Title).unwrap();
    let covers = phone.tracks(&ids).unwrap().iter().filter(|t| covered(&phone, t)).count();
    assert_eq!((ids.len(), covers), (TRACKS, TRACKS));

    phone.set_offline(&ids[..DOWNLOADS], true).unwrap();
    let start = Instant::now();
    let report = client.download_pending(&AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!(report.done, DOWNLOADS, "{report:?}");
    let bytes: u64 = phone
        .downloaded_tracks()
        .unwrap()
        .iter()
        .map(|t| t.file.as_ref().unwrap().metadata().unwrap().len())
        .sum();
    let rate = bytes as f64 / 1e6 / start.elapsed().as_secs_f64();
    println!("{DOWNLOADS} downloads, {} MB: {:?}, {rate:.0} MB/s", bytes / 1_000_000, start.elapsed());
}

fn covered(library: &Library, track: &music_core::Track) -> bool {
    track.art_key.as_ref().is_some_and(|key| Path::exists(&library.cover_path(key)))
}

fn time<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = work();
    println!("{what}: {:?}", start.elapsed());
    result
}
