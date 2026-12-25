//! A desktop and a phone talking over real sockets.

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddrV4, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use music_core::{Availability, Library, SortOrder, TagEdit};
use music_sync::{
    Activity, Client, DownloadReport, Error, Phone as App, PhoneStatus, Problem, Server, ServerEvent,
};
use rusqlite::Connection;
use tempfile::TempDir;

struct Desktop {
    dir: TempDir,
    library: Arc<Library>,
    server: Option<Server>,
    paired: Arc<Mutex<Vec<String>>>,
}

impl Desktop {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("music")).unwrap();
        let library = Arc::new(Library::open(&dir.path().join("data")).unwrap());
        library.add_folder(&dir.path().join("music")).unwrap();
        let mut desktop = Self { dir, library, server: None, paired: Arc::default() };
        desktop.start();
        desktop
    }

    fn start(&mut self) {
        let paired = self.paired.clone();
        let on_event = move |event| {
            if let ServerEvent::Paired(device) = event {
                paired.lock().unwrap().push(device.name);
            }
        };
        let dir = self.dir.path().join("sync");
        self.server = Some(Server::start(self.library.clone(), &dir, "Desk", on_event).unwrap());
    }

    fn server(&self) -> &Server {
        self.server.as_ref().unwrap()
    }

    fn address(&self) -> SocketAddrV4 {
        format!("127.0.0.1:{}", self.server().port()).parse().unwrap()
    }

    /// A pairing code that leads through `address`.
    fn code(&self, address: SocketAddrV4) -> String {
        let text = self.server().new_pairing_code().unwrap().text;
        let (start, rest) = text.split_once("&a=").unwrap();
        format!("{start}&a={address}&{}", rest.split_once('&').unwrap().1)
    }

    fn music(&self, name: &str) -> PathBuf {
        self.dir.path().join("music").join(name)
    }

    /// Adds a song of about `kilobytes` with sound that does not repeat, and scans.
    fn song(&self, name: &str, kilobytes: u32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(self.music(name), spec).unwrap();
        let mut noise = 1u32;
        for _ in 0..kilobytes * 512 {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            wav.write_sample((noise >> 16) as i16).unwrap();
        }
        wav.finalize().unwrap();
        self.scan();
    }

    fn scan(&self) {
        let report = self.library.scan(&AtomicBool::new(false), &|_| {}).unwrap();
        assert!(report.failed.is_empty(), "{report:?}");
    }
}

struct Phone {
    dir: TempDir,
    library: Arc<Library>,
}

impl Phone {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let library = Arc::new(Library::open(&dir.path().join("data")).unwrap());
        Self { dir, library }
    }

    fn downloads(&self) -> PathBuf {
        self.dir.path().join("downloads")
    }

    fn try_pair(&self, code: &str) -> music_sync::Result<Client> {
        Client::pair(self.library.clone(), &self.dir.path().join("sync"), &self.downloads(), code, "Phone")
    }

    fn pair(&self, desktop: &Desktop) -> Client {
        self.try_pair(&desktop.code(desktop.address())).unwrap()
    }

    fn reopen(&self) -> Client {
        Client::open(self.library.clone(), &self.dir.path().join("sync"), &self.downloads()).unwrap().unwrap()
    }

    fn ids(&self) -> Vec<i64> {
        self.library.track_ids(SortOrder::Title).unwrap()
    }

    fn partials(&self) -> Vec<PathBuf> {
        files(&self.downloads().join("partial"))
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file()).collect()
}

fn download(client: &Client) -> DownloadReport {
    client.download_pending(&AtomicBool::new(false), &|_| {}).unwrap()
}

/// Bad Wi-Fi: passes traffic on, but breaks each connection after `limit` bytes from the desktop.
struct BadNetwork {
    address: SocketAddrV4,
    limit: Arc<AtomicU64>,
    passed: Arc<AtomicU64>,
    connections: Arc<AtomicU64>,
}

impl BadNetwork {
    fn new(to: SocketAddrV4, limit: u64) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port()).parse().unwrap();
        let network = Self {
            address,
            limit: Arc::new(limit.into()),
            passed: Arc::default(),
            connections: Arc::default(),
        };
        let (limit, passed) = (network.limit.clone(), network.passed.clone());
        let connections = network.connections.clone();
        thread::spawn(move || {
            for phone in listener.incoming() {
                connections.fetch_add(1, Ordering::Relaxed);
                let mut phone = phone.unwrap();
                let Ok(mut desktop) = TcpStream::connect(to) else { continue };
                let (mut phone_in, mut desktop_out) =
                    (phone.try_clone().unwrap(), desktop.try_clone().unwrap());
                thread::spawn(move || std::io::copy(&mut phone_in, &mut desktop_out));
                let (limit, passed) = (limit.clone(), passed.clone());
                thread::spawn(move || {
                    let mut left = limit.load(Ordering::Relaxed);
                    let mut buffer = [0; 16 * 1024];
                    while let Ok(n @ 1..) = desktop.read(&mut buffer) {
                        let n = (n as u64).min(left);
                        if phone.write_all(&buffer[..n as usize]).is_err() {
                            break;
                        }
                        passed.fetch_add(n, Ordering::Relaxed);
                        left -= n;
                        if left == 0 {
                            break;
                        }
                    }
                    let _ = phone.shutdown(std::net::Shutdown::Both);
                    let _ = desktop.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        network
    }
}

/// A plain request, as a player makes it. Returns the head and the body.
fn player(url: &str, headers: &str) -> (String, Vec<u8>) {
    let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let mut tcp = TcpStream::connect(host).unwrap();
    write!(tcp, "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{headers}\r\n").unwrap();
    let mut answer = Vec::new();
    tcp.read_to_end(&mut answer).unwrap();
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (String::from_utf8(answer[..split].to_vec()).unwrap().to_lowercase(), answer[split + 4..].to_vec())
}

#[test]
fn pairs_syncs_streams_and_downloads() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 300);
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(300, 300).write_to(&mut picture, image::ImageFormat::Png).unwrap();
    fs::create_dir(desktop.music("album")).unwrap();
    fs::write(desktop.music("album/cover.png"), picture.into_inner()).unwrap();
    desktop.song("album/b.wav", 300);

    let client = phone.pair(&desktop);
    assert_eq!(client.server_name(), "Desk");
    assert_eq!(*desktop.paired.lock().unwrap(), ["Phone"]);
    let report = client.sync().unwrap();
    assert_eq!((report.changed, report.removed, report.to_download), (2, 0, 0));
    let tracks = phone.library.tracks(&phone.ids()).unwrap();
    assert_eq!(tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    let key = tracks[1].art_key.as_ref().unwrap();
    let covers = [&desktop.library, &phone.library].map(|l| fs::read(l.cover_path(key)).unwrap());
    assert_eq!(covers[0], covers[1]);

    let original = fs::read(desktop.music("a.wav")).unwrap();
    let url = client.playback_source(tracks[0].id).unwrap();
    let (head, body) = player(&url, "");
    assert!(head.starts_with("http/1.1 200") && head.contains("content-type: audio/wav"), "{head}");
    assert_eq!(body, original);
    let (head, body) = player(&url, "Range: bytes=1000-1999\r\n");
    assert!(head.starts_with("http/1.1 206"), "{head}");
    assert!(head.contains(&format!("content-range: bytes 1000-1999/{}", original.len())), "{head}");
    assert_eq!(body, original[1000..2000]);
    assert!(player(&url, "Range: bytes=99999999-\r\n").0.starts_with("http/1.1 416"));
    let guess = url.rsplit_once('/').unwrap().0.rsplit_once('/').unwrap().0.to_owned();
    assert!(player(&format!("{guess}/wrong/{}.wav", tracks[0].id), "").0.starts_with("http/1.1 404"));

    phone.library.set_offline(&[tracks[0].id], true).unwrap();
    assert_eq!(download(&client).done, 1);
    let source = client.playback_source(tracks[0].id).unwrap();
    assert_eq!(fs::read(&source).unwrap(), original);
    assert!(phone.partials().is_empty());
    // The desktop is not needed any more.
    drop(desktop);
    assert_eq!(client.playback_source(tracks[0].id).unwrap(), source);
}

#[test]
fn ratings_and_plays_cross_over() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 10);
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    let there = desktop.library.track_ids(SortOrder::Title).unwrap()[0];
    let here = phone.ids()[0];
    phone.library.set_rating(&[here], Some(4)).unwrap();
    // Enough that the request is larger than the limit for other requests.
    (0..500).for_each(|at| phone.library.record_play(here, at).unwrap());
    desktop.library.record_play(there, 2).unwrap();
    client.sync().unwrap();
    for (library, id) in [(&desktop.library, there), (&phone.library, here)] {
        let stats = library.track_stats(&[id]).unwrap().remove(0);
        assert_eq!((stats.rating, stats.play_count), (Some(4), 501));
    }
}

#[test]
fn pairing_code_works_once_and_can_be_cancelled() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    let code = desktop.code(desktop.address());
    phone.try_pair(&code).unwrap();
    assert!(matches!(Phone::new().try_pair(&code), Err(Error::PairingRefused)));
    let code = desktop.code(desktop.address());
    desktop.server().cancel_pairing();
    assert!(matches!(phone.try_pair(&code), Err(Error::PairingRefused)));
    // Pairing again replaces the entry of the same phone.
    phone.pair(&desktop);
    assert_eq!(desktop.server().devices().len(), 1);
}

#[test]
fn another_desktop_at_the_address_is_refused() {
    let (desktop, other) = (Desktop::new(), Desktop::new());
    let code = desktop.code(other.address());
    drop(desktop);
    assert!(matches!(Phone::new().try_pair(&code), Err(Error::Unreachable)));
}

#[test]
fn removed_phone_is_locked_out() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    desktop.server().remove_device(&desktop.server().devices()[0].id).unwrap();
    assert!(matches!(client.sync(), Err(Error::NotPaired)));
}

#[test]
fn unpairing_keeps_downloads_and_pairing_again_restores_ids() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 10);
    desktop.song("b.wav", 20);
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    let ids = phone.ids();
    phone.library.set_offline(&ids[..1], true).unwrap();
    download(&client);
    client.unpair().unwrap();
    assert!(desktop.server().devices().is_empty());
    assert_eq!(phone.ids(), ids[..1]);
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    assert_eq!(phone.ids(), ids);
    assert!(phone.library.pending_downloads().unwrap().is_empty());
}

#[test]
fn restarted_apps_find_each_other() {
    let (mut desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 10);
    drop(phone.pair(&desktop));
    desktop.server = None;
    let client = phone.reopen();
    desktop.start();
    client.set_addresses(vec![desktop.address()]).unwrap();
    assert_eq!(client.sync().unwrap().changed, 1);
}

#[test]
fn desktop_with_a_new_address_is_found_again() {
    let (mut desktop, phone) = (Desktop::new(), Phone::new());
    let client = phone.pair(&desktop);
    // Holds the port, so that the server has to come back on another one.
    let old = desktop.address();
    desktop.server = None;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let _taken = loop {
        match TcpListener::bind(("0.0.0.0", old.port())) {
            Ok(listener) => break listener,
            Err(e) => assert!(std::time::Instant::now() < deadline, "{e}"),
        }
        thread::sleep(std::time::Duration::from_millis(20));
    };
    desktop.start();
    assert_ne!(desktop.address(), old);
    client.sync().unwrap();
}

#[test]
fn download_survives_a_network_that_keeps_breaking() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 4000);
    let network = BadNetwork::new(desktop.address(), 700_000);
    let client = phone.try_pair(&desktop.code(network.address)).unwrap();
    client.sync().unwrap();
    phone.library.set_offline(&phone.ids(), true).unwrap();
    network.passed.store(0, Ordering::Relaxed);
    assert_eq!(download(&client).done, 1);
    let original = fs::read(desktop.music("a.wav")).unwrap();
    assert_eq!(fs::read(client.playback_source(phone.ids()[0]).unwrap()).unwrap(), original);
    assert!(network.connections.load(Ordering::Relaxed) > 5);
    let passed = network.passed.load(Ordering::Relaxed);
    assert!(passed < original.len() as u64 * 11 / 10, "sent {passed} for {}", original.len());
}

#[test]
fn player_does_not_notice_a_broken_connection() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 2000);
    let network = BadNetwork::new(desktop.address(), 700_000);
    let client = phone.try_pair(&desktop.code(network.address)).unwrap();
    client.sync().unwrap();
    let (_, body) = player(&client.playback_source(phone.ids()[0]).unwrap(), "Range: bytes=5-\r\n");
    assert!(body == fs::read(desktop.music("a.wav")).unwrap()[5..]);
}

/// Downloads until about half has arrived, then cancels.
fn download_half(client: &Client) {
    let cancel = AtomicBool::new(false);
    let report = client
        .download_pending(&cancel, &|p| {
            if p.bytes_done > p.bytes_total / 2 {
                cancel.store(true, Ordering::Relaxed);
                // Cancelling takes a moment. Without this the rest would arrive meanwhile.
                thread::sleep(std::time::Duration::from_millis(5));
            }
        })
        .unwrap();
    assert_eq!((report.done, report.cancelled), (0, true));
}

#[test]
fn cancelled_download_continues_later() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 20_000);
    let network = BadNetwork::new(desktop.address(), u64::MAX);
    let client = phone.try_pair(&desktop.code(network.address)).unwrap();
    client.sync().unwrap();
    phone.library.set_offline(&phone.ids(), true).unwrap();
    download_half(&client);
    drop(client);
    let size = fs::metadata(&phone.partials()[0]).unwrap().len();
    assert!(size > 5_000_000, "{size}");

    let client = phone.reopen();
    network.passed.store(0, Ordering::Relaxed);
    assert_eq!(download(&client).done, 1);
    let original = fs::read(desktop.music("a.wav")).unwrap();
    assert!(fs::read(client.playback_source(phone.ids()[0]).unwrap()).unwrap() == original);
    let rest = original.len() as u64 - size;
    assert!(network.passed.load(Ordering::Relaxed) < rest * 11 / 10 + 100_000);
}

#[test]
fn partial_file_of_an_old_version_is_not_continued() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 20_000);
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    phone.library.set_offline(&phone.ids(), true).unwrap();
    download_half(&client);
    // Not synced, so the phone still expects the old version.
    desktop.song("a.wav", 300);
    assert_eq!(download(&client).done, 1);
    let original = fs::read(desktop.music("a.wav")).unwrap();
    assert!(fs::read(client.playback_source(phone.ids()[0]).unwrap()).unwrap() == original);
    assert!(phone.partials().is_empty());
}

#[test]
fn damaged_partial_file_is_noticed() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 20_000);
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    phone.library.set_offline(&phone.ids(), true).unwrap();
    download_half(&client);
    let partial = phone.partials().remove(0);
    let mut bytes = fs::read(&partial).unwrap();
    bytes[1000] ^= 1;
    fs::write(&partial, bytes).unwrap();
    assert_eq!(download(&client).done, 1);
    let original = fs::read(desktop.music("a.wav")).unwrap();
    assert!(fs::read(client.playback_source(phone.ids()[0]).unwrap()).unwrap() == original);
}

#[test]
fn complete_partial_file_is_not_fetched_again() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 2000);
    let network = BadNetwork::new(desktop.address(), u64::MAX);
    let client = phone.try_pair(&desktop.code(network.address)).unwrap();
    client.sync().unwrap();
    let id = phone.ids()[0];
    phone.library.set_offline(&[id], true).unwrap();
    // As if the app was killed between the last byte and the rename.
    let version = phone.library.pending_downloads().unwrap().remove(0).version;
    let partial = phone.downloads().join("partial").join(format!("{id}-{version}.part"));
    fs::copy(desktop.music("a.wav"), partial).unwrap();
    network.passed.store(0, Ordering::Relaxed);
    assert_eq!(download(&client).done, 1);
    assert!(network.passed.load(Ordering::Relaxed) < 10_000);
}

#[test]
fn one_unreadable_file_does_not_stop_the_others() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 10);
    desktop.song("b.wav", 20);
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    phone.library.set_offline(&phone.ids(), true).unwrap();
    fs::remove_file(desktop.music("a.wav")).unwrap();
    let report = download(&client);
    assert_eq!((report.done, report.failed.len()), (1, 1));
}

#[test]
fn startup_repairs_the_download_folder_and_leaves_foreign_files() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 10);
    desktop.song("b.wav", 20);
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    let ids = phone.ids();
    phone.library.set_offline(&ids, true).unwrap();
    download(&client);
    drop(client);
    fs::remove_file(phone.library.remote_track(ids[1]).unwrap().unwrap().file.unwrap()).unwrap();
    for name in ["99-ab-cd.wav", "my own song.mp3", "01-02.mp3"] {
        fs::write(phone.downloads().join(name), "x").unwrap();
    }
    // iOS gives the app folder a new path with each update.
    let moved = phone.dir.path().join("moved");
    fs::rename(phone.downloads(), &moved).unwrap();
    let client =
        Client::open(phone.library.clone(), &phone.dir.path().join("sync"), &moved).unwrap().unwrap();
    let source = PathBuf::from(client.playback_source(ids[0]).unwrap());
    assert!(source.starts_with(&moved) && source.exists());
    let pending = phone.library.pending_downloads().unwrap();
    assert_eq!(pending.iter().map(|t| t.id).collect::<Vec<_>>(), ids[1..]);
    let mut names: Vec<_> =
        files(&moved).iter().map(|p| p.file_name().unwrap().to_str().unwrap().to_owned()).collect();
    names.sort();
    assert_eq!(
        names[..2],
        ["01-02.mp3".to_owned(), source.file_name().unwrap().to_str().unwrap().to_owned()]
    );
    assert_eq!(names[2..], ["my own song.mp3"]);
}

#[test]
fn files_with_the_same_sound_become_one_song() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 300);
    desktop.song("b.wav", 200);
    let own = phone.dir.path().join("music");
    fs::create_dir(&own).unwrap();
    fs::copy(desktop.music("a.wav"), own.join("my a.wav")).unwrap();
    // Same size and length, but one sample differs.
    let mut other = fs::read(desktop.music("b.wav")).unwrap();
    *other.last_mut().unwrap() ^= 1;
    fs::write(own.join("my b.wav"), other).unwrap();
    phone.library.add_folder(&own).unwrap();
    phone.library.scan(&AtomicBool::new(false), &|_| {}).unwrap();
    // Not identical any more, but it sounds the same.
    let edit = TagEdit { title: Some("A".into()), genre: Some("Rock".into()), ..TagEdit::default() };
    desktop.library.edit_tags(desktop.library.search("a").unwrap()[0], &edit).unwrap();

    let network = BadNetwork::new(desktop.address(), u64::MAX);
    let client = phone.try_pair(&desktop.code(network.address)).unwrap();
    client.sync().unwrap();
    assert_eq!(phone.ids().len(), 4);
    assert_eq!(client.merge_own_files(&AtomicBool::new(true), &|_, _| {}).unwrap(), 0, "cancelled");
    assert_eq!(client.merge_own_files(&AtomicBool::new(false), &|_, _| {}).unwrap(), 1);
    let titles = |ids: &[i64]| -> Vec<String> {
        phone.library.tracks(ids).unwrap().into_iter().map(|t| t.title).collect()
    };
    let ids = phone.ids();
    assert_eq!(titles(&ids), ["A", "b", "my b"]);
    assert_eq!(client.playback_source(ids[0]).unwrap(), own.join("my a.wav").to_str().unwrap());
    assert_eq!(files(&own).len(), 2);

    // Files that differ are not read again.
    network.passed.store(0, Ordering::Relaxed);
    assert_eq!(client.merge_own_files(&AtomicBool::new(false), &|_, _| {}).unwrap(), 0);
    assert_eq!(network.passed.load(Ordering::Relaxed), 0);
}

#[test]
fn lyrics_come_from_the_desktop() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    for name in ["a", "b", "c", "d"] {
        desktop.song(&format!("{name}.wav"), 10);
    }
    for name in ["a", "b", "d"] {
        fs::write(desktop.music(&format!("{name}.lrc")), format!("[00:01.00]Song {name}")).unwrap();
    }
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    let [a, b, c, d] = phone.ids()[..] else { panic!("not four songs") };
    let first_line = |id| client.lyrics(id).map(|l| l.map(|l| l.lines[0].text.clone()));
    assert_eq!(first_line(a).unwrap().as_deref(), Some("Song a"));
    assert_eq!(first_line(c).unwrap(), None);
    // They can change on the desktop without the song changing.
    fs::write(desktop.music("a.lrc"), "New").unwrap();
    assert_eq!(first_line(a).unwrap().as_deref(), Some("New"));
    // A download brings them along.
    phone.library.set_offline(&[b], true).unwrap();
    assert_eq!(download(&client).done, 1);

    drop(desktop);
    assert_eq!(first_line(a).unwrap().as_deref(), Some("New"));
    assert_eq!(first_line(b).unwrap().as_deref(), Some("Song b"));
    assert_eq!(first_line(c).unwrap(), None);
    assert!(matches!(first_line(d), Err(Error::Unreachable)), "never asked");
}

#[test]
fn a_large_cover_comes_from_the_desktop() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 10);
    fs::write(desktop.music("cover.jpg"), "large").unwrap();
    let client = phone.pair(&desktop);
    client.sync().unwrap();
    let id = phone.ids()[0];
    assert_eq!(client.picture(id).unwrap().as_deref(), Some(&b"large"[..]));
    drop(desktop);
    assert_eq!(client.picture(id).unwrap(), None);
}

fn upload(client: &Client) -> DownloadReport {
    client.upload_pending(&AtomicBool::new(false), &|_| {}).unwrap()
}

/// Puts copies of the desktop's songs into the phone's own music, and takes them off the desktop.
fn own_songs(desktop: &Desktop, phone: &Phone, names: &[&str]) -> PathBuf {
    let own = phone.dir.path().join("music");
    fs::create_dir_all(&own).unwrap();
    for name in names {
        fs::rename(desktop.music(name), own.join(name)).unwrap();
    }
    desktop.scan();
    phone.library.add_folder(&own).unwrap();
    phone.library.scan(&AtomicBool::new(false), &|_| {}).unwrap();
    own
}

#[test]
fn own_songs_are_copied_to_the_desktop() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 3000);
    desktop.song("b.wav", 20);
    desktop.song("c.wav", 30);
    desktop.song("here.wav", 40);
    let here = fs::read(desktop.music("here.wav")).unwrap();
    let own = own_songs(&desktop, &phone, &["a.wav", "b.wav", "c.wav", "here.wav"]);
    // The desktop has this one too, under another name.
    fs::write(desktop.music("same.wav"), here).unwrap();
    // It also has other files with these names.
    fs::create_dir(desktop.music("From phone")).unwrap();
    fs::write(desktop.music("From phone/a.wav"), "x").unwrap();
    desktop.library.scan(&AtomicBool::new(false), &|_| {}).unwrap();

    let [a, b, c, same] = phone.ids()[..] else { panic!("not four songs") };
    phone.library.set_rating(&[a], Some(4)).unwrap();
    phone.library.record_play(a, 1).unwrap();
    phone.library.create_playlist("Mine", &[b, a]).unwrap();
    phone.library.queue_uploads(&[a, b, same]).unwrap();
    assert_eq!(phone.library.availability(a).unwrap(), Availability::Uploading);

    let client = phone.pair(&desktop);
    client.sync().unwrap();
    assert_eq!(upload(&client), DownloadReport { done: 3, ..DownloadReport::default() });
    assert_eq!(fs::read(desktop.music("From phone/a.wav")).unwrap(), b"x");
    let copy = fs::read(desktop.music("From phone/a (2).wav")).unwrap();
    assert!(copy == fs::read(own.join("a.wav")).unwrap());
    assert!(desktop.music("From phone/b.wav").exists() && !desktop.music("From phone/here.wav").exists());
    assert!(files(&desktop.dir.path().join("sync/uploads")).is_empty());

    // Both devices now know it as one song, with everything that the phone knew about it.
    client.sync().unwrap();
    assert_eq!(client.merge_own_files(&AtomicBool::new(false), &|_, _| {}).unwrap(), 3);
    assert_eq!(phone.ids().len(), 4);
    let places = [a, b, c, same].map(|id| phone.library.availability(id).unwrap());
    assert_eq!(places, [Availability::Both, Availability::Both, Availability::Own, Availability::Both]);
    let there = phone.library.remote_track(a).unwrap().unwrap().remote_id.unwrap();
    let stats = &desktop.library.track_stats(&[there]).unwrap()[0];
    assert_eq!((stats.rating, stats.play_count), (Some(4), 1));
    let playlists = desktop.library.playlists().unwrap();
    let items = desktop.library.playlist_items(playlists[0].id).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[1].track, there);
    // A scan finds nothing new.
    let report = desktop.library.scan(&AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!((report.added, report.moved, report.missing), (0, 0, 0));
    // Only one song is left to copy.
    assert_eq!(phone.library.tracks_only_here().unwrap(), [c]);
}

#[test]
fn copying_continues_after_a_broken_connection() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 6000);
    own_songs(&desktop, &phone, &["a.wav"]);
    let network = BadNetwork::new(desktop.address(), u64::MAX);
    let client = phone.try_pair(&desktop.code(network.address)).unwrap();
    // From now on, no connection lasts longer than a few answers.
    network.limit.store(1500, Ordering::Relaxed);
    phone.library.queue_uploads(&phone.ids()).unwrap();
    let stop = AtomicBool::new(false);
    let report = client.upload_pending(&stop, &|p| {
        if p.bytes_done > 2_000_000 {
            stop.store(true, Ordering::Relaxed);
            // The client looks at it every 100 ms, and could be done by then.
            thread::sleep(std::time::Duration::from_millis(300));
        }
    });
    assert!(report.unwrap().cancelled);
    let partial = files(&desktop.dir.path().join("sync/uploads"));
    assert!(fs::metadata(&partial[0]).unwrap().len() >= 2_000_000);

    let first = Mutex::new(None);
    let report = client.upload_pending(&AtomicBool::new(false), &|p| {
        if p.bytes_done > 0 {
            first.lock().unwrap().get_or_insert(p.bytes_done);
        }
    });
    assert_eq!(report.unwrap().done, 1);
    assert!(first.lock().unwrap().unwrap() >= 2_000_000, "it did not start over");
    assert!(network.connections.load(Ordering::Relaxed) > 3);
    assert!(desktop.music("From phone/a.wav").exists());
}

#[test]
fn desktop_only_takes_songs_and_only_with_a_folder() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 20);
    desktop.song("b.wav", 30);
    let own = own_songs(&desktop, &phone, &["a.wav", "b.wav"]);
    let client = phone.pair(&desktop);
    phone.library.queue_uploads(&phone.ids()).unwrap();
    let outside = desktop.dir.path().join("elsewhere");
    fs::create_dir(&outside).unwrap();
    desktop.server().set_upload_folder(Some(outside.clone()));
    assert_eq!(desktop.server().upload_folder().unwrap(), None);
    let refused = client.upload_pending(&AtomicBool::new(false), &|_| {});
    assert!(matches!(refused, Err(Error::NoFolder)), "{refused:?}");
    assert_eq!(phone.library.pending_uploads().unwrap().len(), 2, "they wait");

    // One of them is not a song any more.
    fs::write(own.join("a.wav"), "not sound").unwrap();
    desktop.library.add_folder(&outside).unwrap();
    let report = upload(&client);
    assert_eq!((report.done, report.failed.len()), (1, 1), "{report:?}");
    assert_eq!(files(&outside), [outside.join("b.wav")]);
    assert!(phone.library.pending_uploads().unwrap().is_empty());
}

#[test]
fn library_survives_the_database_check() {
    // All the triggers together must not upset SQLite's own consistency check.
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 10);
    phone.pair(&desktop).sync().unwrap();
    for dir in [&desktop.dir, &phone.dir] {
        let conn = Connection::open(dir.path().join("data/library.db")).unwrap();
        let ok: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(ok, "ok");
        conn.execute("INSERT INTO tracks_fts (tracks_fts, rank) VALUES ('integrity-check', 1)", []).unwrap();
    }
}

/// The phone's app, which works on its own.
fn app(phone: &Phone) -> App {
    App::open(phone.library.clone(), &phone.dir.path().join("sync"), &phone.downloads()).unwrap()
}

fn wait_for(app: &App, what: &str, condition: impl Fn(&PhoneStatus) -> bool) -> PhoneStatus {
    let start = std::time::Instant::now();
    loop {
        let status = app.status();
        if condition(&status) {
            return status;
        }
        assert!(start.elapsed().as_secs() < 30, "waited too long for {what}: {status:?}");
        thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn synced(status: &PhoneStatus) -> bool {
    status.synced_at.is_some() && status.activity == Activity::Idle
}

#[test]
fn app_syncs_downloads_and_removes() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 300);
    desktop.song("b.wav", 300);
    let phone_app = app(&phone);
    assert_eq!(phone_app.status(), PhoneStatus::default());
    let versions = Arc::new(Mutex::new(Vec::new()));
    let seen = versions.clone();
    phone_app.listen(move |status| seen.lock().unwrap().push(status.list_version));
    phone_app.pair(&desktop.code(desktop.address()), "Phone").unwrap();
    let status = wait_for(&phone_app, "the first sync", synced);
    assert_eq!(status.desktop.as_deref(), Some("Desk"));
    assert_eq!(status.offline.not_downloaded, 2);
    assert_eq!(versions.lock().unwrap().last(), Some(&1));

    let ids = phone.ids();
    let streamed = phone_app.playback_source(ids[0]).unwrap();
    phone_app.download_all().unwrap();
    let status = wait_for(&phone_app, "the downloads", |s| s.offline.downloaded == 2);
    assert_eq!((status.offline.waiting, status.offline.not_downloaded), (0, 0));
    assert!(fs::exists(phone_app.playback_source(ids[0]).unwrap()).unwrap());
    wait_for(&phone_app, "the end", |s| s.download.is_none());

    // The queue of a player still has the URL. Now it must work without the desktop.
    drop(desktop);
    assert_eq!(player(&streamed, "Range: bytes=10-19\r\n").1.len(), 10);

    phone_app.set_offline(&ids[..1], false).unwrap();
    assert_eq!(phone_app.status().offline.downloaded, 1);
    assert_eq!(files(&phone.downloads()).len(), 1);
    phone_app.sync();
    wait_for(&phone_app, "the failure", |s| s.sync_problem == Some(Problem::Unreachable));

    let time = phone_app.status().synced_at;
    drop(phone_app);
    let phone_app = app(&phone);
    assert_eq!(phone_app.status().synced_at, time);
    phone_app.unpair().unwrap();
    assert_eq!(phone_app.status().desktop, None);
    assert_eq!(phone.ids(), ids[1..]);
}

#[test]
fn app_copies_songs_and_ties_them_to_their_copies() {
    let (mut desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 300);
    desktop.song("b.wav", 200);
    own_songs(&desktop, &phone, &["a.wav", "b.wav"]);
    let phone_app = app(&phone);
    phone_app.pair(&desktop.code(desktop.address()), "Phone").unwrap();
    let status = wait_for(&phone_app, "the first sync", synced);
    assert_eq!((status.offline.only_here, status.upload), (2, None));

    desktop.server = None;
    phone_app.upload_all().unwrap();
    wait_for(&phone_app, "the wait", |s| {
        s.upload_problem == Some(Problem::Unreachable) && s.upload.is_some()
    });
    assert!(phone_app.is_waiting());
    desktop.start();
    let status = wait_for(&phone_app, "the copies", |s| s.offline.only_here == 0 && s.upload.is_none());
    assert_eq!(status.upload_problem, None);
    assert_eq!(files(&desktop.music("From phone")).len(), 2);
    assert_eq!(phone.ids().len(), 2);
}

#[test]
fn app_waits_for_a_desktop_that_goes_away() {
    let (mut desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 20_000);
    let network = BadNetwork::new(desktop.address(), u64::MAX);
    let phone_app = app(&phone);
    phone_app.pair(&desktop.code(network.address), "Phone").unwrap();
    wait_for(&phone_app, "the first sync", synced);
    desktop.server = None;
    phone_app.download_all().unwrap();
    let status = wait_for(&phone_app, "the problem", |s| s.download_problem == Some(Problem::Unreachable));
    assert!(status.download.is_some(), "it must keep trying");
    desktop.start();
    let status = wait_for(&phone_app, "the download", |s| s.offline.downloaded == 1 && s.download.is_none());
    assert_eq!(status.download_problem, None);
}

#[test]
fn cancelled_downloads_leave_nothing_behind() {
    let (desktop, phone) = (Desktop::new(), Phone::new());
    desktop.song("a.wav", 60_000);
    let phone_app = app(&phone);
    phone_app.pair(&desktop.code(desktop.address()), "Phone").unwrap();
    wait_for(&phone_app, "the first sync", synced);
    phone_app.download_all().unwrap();
    wait_for(&phone_app, "the start", |_| !phone.partials().is_empty());
    phone_app.cancel_downloads().unwrap();
    let status = wait_for(&phone_app, "the end", |s| s.download.is_none() && phone.partials().is_empty());
    assert_eq!((status.offline.downloaded, status.offline.waiting), (0, 0));
    // The app can still download afterwards.
    phone_app.set_offline(&phone.ids(), true).unwrap();
    wait_for(&phone_app, "the download", |s| s.offline.downloaded == 1);
}
