//! Phones that control the player of a desktop, over real sockets. Only the player is fake.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use music_core::{Library, SortOrder};
use music_sync::control::{
    Command, Connection, NowPlaying, Output, Player, QueueItem, QueueView, Remote, RemoteState, Repeat,
    SongRef, Stage, Status,
};
use music_sync::{Phone, Server};
use tempfile::TempDir;

/// Adds a song and returns its bytes. `seed` makes the sound different.
fn song(folder: &Path, name: &str, seed: u32, samples: u32) -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let file = folder.join(name);
    let mut wav = hound::WavWriter::create(&file, spec).unwrap();
    let mut noise = seed;
    for _ in 0..samples {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        wav.write_sample((noise >> 16) as i16).unwrap();
    }
    wav.finalize().unwrap();
    fs::read(file).unwrap()
}

fn library(dir: &Path) -> Arc<Library> {
    fs::create_dir(dir.join("music")).unwrap();
    let library = Arc::new(Library::open(&dir.join("data")).unwrap());
    library.add_folder(&dir.join("music")).unwrap();
    library
}

fn scan(library: &Library) {
    assert!(library.scan(&AtomicBool::new(false), &|_| {}).unwrap().failed.is_empty());
}

/// Has a queue and does as it is told, but makes no sound.
struct FakePlayer {
    library: Arc<Library>,
    queue: Mutex<Vec<SongRef>>,
    source: Mutex<String>,
    status: Mutex<Status>,
}

impl FakePlayer {
    fn show(&self, index: usize) {
        let song = self.queue.lock().unwrap().get(index).cloned();
        let mut status = self.status.lock().unwrap();
        status.item = song.as_ref().map(|_| index as i64);
        status.position_ms = 0;
        status.song = song.map(|song| match song {
            SongRef::Computer(id) => {
                let track = self.library.tracks(&[id]).unwrap().pop().unwrap();
                let (title, artist, album) = (track.title, track.artist, track.album);
                NowPlaying { owner: None, id, title, artist, album, duration_ms: track.duration_ms }
            }
            SongRef::Phone(s) => NowPlaying {
                owner: Some(s.owner),
                id: s.id,
                title: s.title,
                artist: s.artist,
                album: s.album,
                duration_ms: s.duration_ms,
            },
        });
    }
}

impl Player for FakePlayer {
    fn queue_mark(&self) -> u64 {
        // The real one is a hash too.
        let mut hasher = DefaultHasher::new();
        format!("{:?}", self.queue()).hash(&mut hasher);
        hasher.finish()
    }

    /// Everything is the user's own, and a song's place in the library is its item.
    fn queue(&self) -> QueueView {
        let songs = self.queue.lock().unwrap();
        let next = self.status().item.map_or(0, |item| item as usize + 1);
        let items: Vec<_> = (next..songs.len())
            .map(|i| QueueItem {
                item: i as i64,
                song: NowPlaying {
                    id: match &songs[i] {
                        SongRef::Computer(id) => *id,
                        SongRef::Phone(song) => song.id,
                    },
                    ..NowPlaying::default()
                },
            })
            .collect();
        QueueView {
            own: items.len(),
            items,
            source: self.source.lock().unwrap().clone(),
            ..QueueView::default()
        }
    }

    fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    fn run(&self, command: Command) -> Result<(), String> {
        let item = self.status().item.unwrap_or(0) as usize;
        match command {
            Command::Play => self.status.lock().unwrap().playing = true,
            Command::Pause => self.status.lock().unwrap().playing = false,
            Command::Next { .. } => self.show(item + 1),
            Command::Previous { .. } => self.show(item - 1),
            Command::Seek { position_ms, .. } => self.status.lock().unwrap().position_ms = position_ms,
            Command::SetVolume { volume } => self.status.lock().unwrap().volume = volume,
            Command::SetMuted { muted } => self.status.lock().unwrap().muted = muted,
            Command::SetShuffle { shuffle } => self.status.lock().unwrap().shuffle = shuffle,
            Command::SetRepeat { repeat } => self.status.lock().unwrap().repeat = repeat,
            Command::Start { songs, index, position_ms, source, .. } => {
                *self.source.lock().unwrap() = source;
                *self.queue.lock().unwrap() = songs;
                self.show(index);
                let mut status = self.status.lock().unwrap();
                (status.playing, status.position_ms) = (true, position_ms);
            }
            Command::PlayNext { .. } => return Err("not today".into()),
            Command::Enqueue { songs } => self.queue.lock().unwrap().extend(songs),
            Command::JumpTo { item } => self.show(item as usize),
            Command::Remove { item } => drop(self.queue.lock().unwrap().remove(item as usize)),
            Command::Move { .. } | Command::SetMixFilter { .. } => {}
        }
        Ok(())
    }
}

struct Desktop {
    dir: TempDir,
    library: Arc<Library>,
    player: Arc<FakePlayer>,
    stage: Arc<Stage>,
    server: Option<Server>,
}

impl Desktop {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let library = library(dir.path());
        for (i, name) in ["Alpha.wav", "Bravo.wav", "Charlie.wav"].into_iter().enumerate() {
            song(&dir.path().join("music"), name, i as u32 + 1, 44100 * 2);
        }
        scan(&library);
        let player = Arc::new(FakePlayer {
            library: library.clone(),
            queue: Mutex::default(),
            source: Mutex::default(),
            status: Mutex::default(),
        });
        let stage = Stage::new(library.clone(), "Desk", &dir.path().join("arriving"), || {}).unwrap();
        stage.set_player(Some(player.clone()));
        let mut desktop = Self { dir, library, player, stage, server: None };
        desktop.start();
        desktop
    }

    fn start(&mut self) {
        let server =
            Server::start(self.library.clone(), &self.dir.path().join("sync"), "Desk", |_| {}).unwrap();
        server.share_player(self.stage.clone());
        self.server = Some(server);
    }

    fn server(&self) -> &Server {
        self.server.as_ref().unwrap()
    }

    fn queue_len(&self) -> usize {
        self.player.queue.lock().unwrap().len()
    }
}

struct Handset {
    dir: TempDir,
    library: Arc<Library>,
    phone: Phone,
}

impl Handset {
    fn new(desktop: &Desktop) -> Self {
        let dir = TempDir::new().unwrap();
        let library = library(dir.path());
        let phone =
            Phone::open(library.clone(), &dir.path().join("sync"), &dir.path().join("downloads")).unwrap();
        phone.remote().set_visible(true);
        let handset = Self { dir, library, phone };
        let code = desktop.server().new_pairing_code().unwrap().text;
        // Only loopback is sure to work wherever the tests run.
        let (start, rest) = code.split_once("&a=").unwrap();
        let port = desktop.server().port();
        let code = format!("{start}&a=127.0.0.1:{port}&{}", rest.split_once('&').unwrap().1);
        handset.phone.pair(&code, "Phone").unwrap();
        wait("the connection", || handset.state().connection == Connection::Connected);
        wait("the sync", || handset.phone.status().synced_at.is_some());
        handset
    }

    fn remote(&self) -> &Arc<Remote> {
        self.phone.remote()
    }

    fn state(&self) -> RemoteState {
        self.remote().state()
    }

    fn status(&self) -> Status {
        self.state().status.unwrap_or_default()
    }

    fn title(&self) -> String {
        self.status().song.map(|song| song.title).unwrap_or_default()
    }

    fn tracks(&self) -> Vec<i64> {
        self.library.track_ids(SortOrder::Title).unwrap()
    }
}

fn wait(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !condition() {
        assert!(Instant::now() < deadline, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_phone_starts_and_controls_music_on_the_desktop() {
    let desktop = Desktop::new();
    let phone = Handset::new(&desktop);
    let remote = phone.remote();
    assert_eq!(phone.state().output, Output::Computer);

    let tracks = phone.tracks();
    remote.start(&tracks, 1, None, String::new(), false).unwrap();
    wait("Bravo", || phone.title() == "Bravo");
    assert_eq!(phone.state().track, Some(tracks[1]));
    assert!(phone.status().playing && phone.state().active);

    // Shown before the desktop has answered.
    remote.toggle().unwrap();
    assert!(!phone.status().playing);
    wait("the pause", || !desktop.player.status().playing);
    remote.seek(Duration::from_millis(1500)).unwrap();
    assert_eq!(phone.status().position_ms, 1500);
    remote.send(Command::SetVolume { volume: 40.0 }).unwrap();
    remote.send(Command::SetRepeat { repeat: Repeat::All }).unwrap();
    wait("all of it", || desktop.player.status().repeat == Repeat::All);
    let status = desktop.player.status();
    assert_eq!((status.position_ms, status.volume), (1500, 40.0));

    // What happens on the desktop shows on the phone.
    desktop.player.show(2);
    desktop.stage.changed();
    wait("Charlie", || phone.title() == "Charlie");
    assert_eq!(phone.status().volume, 40.0);

    remote.enqueue(&tracks[..1]).unwrap();
    wait("the longer queue", || desktop.queue_len() == 4);
    remote.play_next(&tracks).unwrap();
    wait("the reason", || phone.state().notice.is_some_and(|(_, text)| text == "not today"));
}

#[test]
fn the_phone_shows_and_changes_what_is_up_next() {
    let desktop = Desktop::new();
    let phone = Handset::new(&desktop);
    let tracks = phone.tracks();
    let next = || phone.state().queue.map(|queue| queue.tracks.clone()).unwrap_or_default();
    phone.remote().start(&tracks, 0, None, "Library".into(), false).unwrap();
    wait("the queue", || next() == [Some(tracks[1]), Some(tracks[2])]);
    let first = phone.state().queue.unwrap();
    assert_eq!((first.view.source.as_str(), first.view.own), ("Library", 2));

    // Shown before the desktop has answered.
    phone.remote().send(Command::Move { item: 2, after: 0 }).unwrap();
    let moved = phone.state().queue.unwrap();
    assert_eq!(moved.tracks, [Some(tracks[2]), Some(tracks[1])]);
    assert!(moved.version > first.version);
    // This desktop ignores it, and has the last word.
    wait("the real order", || next() == [Some(tracks[1]), Some(tracks[2])]);

    phone.remote().send(Command::Remove { item: 1 }).unwrap();
    assert_eq!(next(), [Some(tracks[2])]);
    wait("the removal", || desktop.queue_len() == 2);
    phone.remote().send(Command::JumpTo { item: 1 }).unwrap();
    assert!(next().is_empty());
    wait("the jump", || phone.title() == "Charlie");

    // Somebody at the desktop adds a song.
    desktop.player.queue.lock().unwrap().push(SongRef::Computer(1));
    desktop.stage.changed();
    wait("the new song", || next().len() == 1);
}

#[test]
fn songs_of_the_phone_play_on_the_desktop() {
    let desktop = Desktop::new();
    let phone = Handset::new(&desktop);
    // Bigger than one piece.
    let bytes = song(&phone.dir.path().join("music"), "Mine.wav", 77, 44100 * 20);
    scan(&phone.library);
    let tracks = phone.tracks();
    assert_eq!(tracks.len(), 4);
    let mine = tracks[3];

    // Moved over while it played on the phone.
    phone.remote().start(&tracks, 3, Some(Duration::from_secs(4)), String::new(), false).unwrap();
    wait("the song", || phone.title() == "Mine");
    assert!(phone.status().position_ms >= 4000);
    assert_eq!(phone.state().track, Some(mine));
    let queue = desktop.player.queue.lock().unwrap().clone();
    let SongRef::Phone(shared) = &queue[3] else { panic!("{queue:?}") };
    assert_eq!(shared.owner, phone.library.device_id().unwrap());
    assert!(matches!(queue[0], SongRef::Computer(_)));

    let key = desktop.stage.add_song(shared);
    let mut arrived = Vec::new();
    desktop.stage.open(&key).unwrap().read_to_end(&mut arrived).unwrap();
    assert!(arrived == bytes, "{} of {} bytes", arrived.len(), bytes.len());
    wait("the end of the transfer", || !phone.state().sending);
    // It did not become part of the desktop's library.
    assert_eq!(desktop.library.track_ids(SortOrder::Title).unwrap().len(), 3);

    desktop.stage.played(&key, 1_700_000_000_000);
    wait("the play", || phone.library.track_stats(&[mine]).unwrap()[0].play_count == 1);

    // A song that is gone fails quickly.
    let mut lost = shared.clone();
    (lost.id, lost.version) = (9999, "x".into());
    let started = Instant::now();
    assert!(desktop.stage.open(&desktop.stage.add_song(&lost)).is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn two_people_who_skip_at_once_skip_one_song() {
    let desktop = Desktop::new();
    let (one, two) = (Handset::new(&desktop), Handset::new(&desktop));
    one.remote().start(&one.tracks(), 0, None, String::new(), false).unwrap();
    wait("the music on both", || one.title() == "Alpha" && two.title() == "Alpha");

    // Both saw the first song.
    let seen = one.status().item;
    one.remote().send(Command::Next { from: seen }).unwrap();
    wait("the skip", || desktop.player.status().item != seen);
    two.remote().send(Command::Next { from: seen }).unwrap();
    two.remote().send(Command::SetVolume { volume: 7.0 }).unwrap();
    wait("the commands", || desktop.player.status().volume == 7.0);
    assert_eq!(desktop.player.status().item, Some(1));
    // One person who presses twice means it.
    one.remote().send(Command::Next { from: seen }).unwrap();
    wait("the second skip", || desktop.player.status().item == Some(2));
    wait("both to agree", || one.title() == "Charlie" && two.title() == "Charlie");
}

#[test]
fn the_music_goes_on_without_the_phone_and_the_phone_comes_back() {
    let mut desktop = Desktop::new();
    let phone = Handset::new(&desktop);
    phone.remote().start(&phone.tracks(), 0, None, String::new(), false).unwrap();
    wait("the music", || phone.title() == "Alpha");

    desktop.server = None;
    wait("the loss", || phone.state().connection == Connection::Searching);
    let state = phone.state();
    assert!(state.active && phone.title() == "Alpha", "still on screen: {state:?}");
    assert!(phone.remote().next().is_err(), "a command must not wait for the desktop");
    assert!(desktop.player.status().playing);

    desktop.player.show(2);
    desktop.start();
    wait("the way back", || phone.title() == "Charlie");
    assert!(phone.state().active);

    // Someone who listens on the phone keeps doing so when the desktop comes back.
    desktop.server = None;
    wait("the second loss", || phone.state().connection == Connection::Searching);
    phone.remote().set_playing_here(true);
    desktop.start();
    wait("the connection", || phone.state().connection == Connection::Connected);
    assert!(!phone.state().active);
    phone.remote().pick(Output::Computer);
    assert!(phone.state().active);

    // Nobody looks and nothing plays here: the phone lets go.
    phone.remote().pick(Output::Here);
    phone.remote().set_visible(false);
    wait("the end", || desktop.stage.connected().is_empty());
    assert_eq!(phone.state().connection, Connection::Off);
    phone.remote().set_visible(true);
    wait("the return", || desktop.stage.connected().len() == 1);

    let id = desktop.server().devices()[0].id.clone();
    desktop.server().remove_device(&id).unwrap();
    wait("the removal", || desktop.stage.connected().is_empty());
}
