//! The computer's side: connects the player with the phones that control it.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Instant;

use music_core::Library;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc::{Sender, channel};

use super::arriving::{Arrivals, ArrivingSong, Ask};
use super::link::{self, WAITING_MESSAGES};
use super::{COMPUTER, Command, Message, PhoneSong, PlayerInfo, QueueView, SongRef, Status, Wanted};
use crate::server::is_cover_key;

/// The largest piece of a song that is accepted.
pub const PART_BODY: usize = 1024 * 1024;
/// The position is sent again when it is off by more than this.
const DRIFT_MS: i64 = 400;

/// Something that makes sound, seen from the phones.
pub trait Player: Send + Sync {
    fn status(&self) -> Status;

    /// Changes whenever [`Player::queue`] does. Asked all the time, so it must be quick.
    fn queue_mark(&self) -> u64;

    fn queue(&self) -> QueueView;

    /// Carries out a command. [`Player::status`] shows the effect as soon as this returns.
    fn run(&self, command: Command) -> Result<(), String>;
}

struct Link {
    /// Tells a new connection of the same phone from the old one.
    number: u64,
    messages: Sender<Message>,
    /// The last command that was carried out.
    seen: u64,
}

/// Who skipped, and where that led.
struct Skip {
    device: String,
    to: Option<i64>,
}

struct Sent {
    status: Status,
    at: Instant,
}

/// Where the music plays, with the phones as its remotes. Outlives the server, because songs of
/// phones stay in the queue when sharing is turned off and on.
pub struct Stage {
    library: Arc<Library>,
    name: String,
    player: Mutex<Option<Arc<dyn Player>>>,
    links: Mutex<HashMap<String, Link>>,
    /// Held for a whole command, so that they happen one after the other.
    turn: Mutex<Option<Skip>>,
    sent: Mutex<Option<Sent>>,
    /// The last queue that was sent, with its mark.
    sent_queue: Mutex<Option<(u64, QueueView)>>,
    songs: Mutex<HashMap<String, PhoneSong>>,
    arrivals: Arrivals,
    covers: Mutex<HashMap<u64, String>>,
    next_number: AtomicU64,
    on_change: Box<dyn Fn() + Send + Sync>,
}

impl Stage {
    /// `name` is what phones show for this computer. `dir` is for songs while they arrive from
    /// phones, and is emptied. `on_change` is called when a phone comes or goes, and when a cover
    /// has arrived.
    pub fn new(
        library: Arc<Library>,
        name: &str,
        dir: &Path,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> crate::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            library,
            name: name.to_owned(),
            player: Mutex::default(),
            links: Mutex::default(),
            turn: Mutex::default(),
            sent: Mutex::default(),
            sent_queue: Mutex::default(),
            songs: Mutex::default(),
            arrivals: Arrivals::new(dir)?,
            covers: Mutex::default(),
            next_number: AtomicU64::new(1),
            on_change: Box::new(on_change),
        }))
    }

    pub fn set_player(&self, player: Option<Arc<dyn Player>>) {
        *lock(&self.player) = player;
    }

    /// Call this after everything that may have changed the player's status, and now and then
    /// while it plays. Phones only hear about it if there is something new.
    pub fn changed(&self) {
        if lock(&self.links).is_empty() {
            return;
        }
        let Some(player) = lock(&self.player).clone() else { return };
        self.tell_queue(&*player, None);
        self.tell(player.status(), None);
    }

    /// Shows a message on all phones.
    pub fn report(&self, reason: &str) {
        for link in lock(&self.links).values() {
            let message = Message::Failed { player: COMPUTER.into(), reason: reason.to_owned() };
            let _ = link.messages.try_send(message);
        }
    }

    /// Ids of the phones that are connected right now.
    pub fn connected(&self) -> Vec<String> {
        lock(&self.links).keys().cloned().collect()
    }

    /// Ends the connection of a phone.
    pub(crate) fn disconnect(&self, device: &str) {
        lock(&self.links).remove(device);
    }

    /// Remembers a phone's song, and returns the key that [`Stage::open`] knows it by. Its cover
    /// is on its way after this.
    pub fn add_song(self: &Arc<Self>, song: &PhoneSong) -> String {
        // All of this comes from a phone, and the key ends up in paths.
        let plain = |text: &str, length| -> String {
            text.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(length).collect()
        };
        let owner = &blake3::hash(song.owner.as_bytes()).to_hex()[..16];
        let key = format!("{owner}/{}/{}.{}", song.id, plain(&song.version, 40), plain(&song.extension, 8));
        lock(&self.songs).entry(key.clone()).or_insert_with(|| song.clone());
        key
    }

    pub fn song(&self, key: &str) -> Option<PhoneSong> {
        lock(&self.songs).get(key).cloned()
    }

    /// Opens a phone's song for the player. Waits for the phone.
    pub fn open(self: &Arc<Self>, key: &str) -> io::Result<ArrivingSong> {
        let song = self.song(key).ok_or(io::ErrorKind::NotFound)?;
        self.fetch_cover(&song);
        let stage: Weak<Self> = Arc::downgrade(self);
        let (key, owned) = (key.to_owned(), key.to_owned());
        let ask: Ask = Arc::new(move |offset| {
            let Some(stage) = stage.upgrade() else { return };
            let request = stage.next_number.fetch_add(1, Ordering::Relaxed);
            if lock(&stage.links).contains_key(&song.owner) {
                stage.arrivals.expect(request, &owned);
                stage.send(&song.owner, Message::Want { request, offset, what: Wanted::Song(song.id) });
            }
        });
        self.arrivals.open(&key, ask)
    }

    fn fetch_cover(&self, song: &PhoneSong) {
        let Some(key) = song.art_key.as_ref().filter(|key| is_cover_key(key)) else { return };
        if self.library.cover_path(key).exists() {
            return;
        }
        let request = self.next_number.fetch_add(1, Ordering::Relaxed);
        lock(&self.covers).insert(request, key.clone());
        self.send(&song.owner, Message::Want { request, offset: 0, what: Wanted::Cover(key.clone()) });
    }

    /// Tells the phone that a song of its own was played. `at` is Unix time in milliseconds.
    pub fn played(&self, key: &str, at: i64) {
        if let Some(song) = self.song(key) {
            self.send(&song.owner, Message::Played { id: song.id, at });
        }
    }

    /// Takes a piece of what was wanted. Returns where to go on.
    pub(crate) fn part(&self, request: u64, offset: u64, size: u64, bytes: &[u8]) -> io::Result<Option<u64>> {
        let cover = lock(&self.covers).remove(&request);
        let Some(key) = cover else { return self.arrivals.part(request, offset, size, bytes) };
        // Covers are small and come in one piece.
        if offset == 0 && size == bytes.len() as u64 && self.library.add_cover(&key, bytes).is_ok() {
            (self.on_change)();
        }
        Ok(None)
    }

    fn send(&self, device: &str, message: Message) {
        let links = lock(&self.links);
        if let Some(link) = links.get(device) {
            // A phone that does not read any more is as good as gone. Its connection will end.
            let _ = link.messages.try_send(message);
        }
    }

    /// Sends a status to all phones if it is new, and in any case to `asked`.
    fn tell(&self, status: Status, asked: Option<&str>) {
        let mut sent = lock(&self.sent);
        let new = sent.as_ref().is_none_or(|sent| is_news(&sent.status, sent.at, &status));
        for (device, link) in &*lock(&self.links) {
            if new || asked == Some(device) {
                let (player, status) = (COMPUTER.into(), status.clone());
                let _ = link.messages.try_send(Message::Status { player, status, seen: link.seen });
            }
        }
        if new {
            *sent = Some(Sent { status, at: Instant::now() });
        }
    }

    /// Sends what is up next to all phones if it is new, and in any case to `asked`.
    fn tell_queue(&self, player: &dyn Player, asked: Option<&str>) {
        let mut sent = lock(&self.sent_queue);
        let mark = player.queue_mark();
        let mut new = false;
        if sent.as_ref().is_none_or(|(last, _)| *last != mark) {
            let queue = player.queue();
            new = sent.as_ref().is_none_or(|(_, last)| *last != queue);
            *sent = Some((mark, queue));
        }
        let Some((_, queue)) = &*sent else { return };
        for (device, link) in &*lock(&self.links) {
            if new || asked == Some(device) {
                let _ =
                    link.messages.try_send(Message::Queue { player: COMPUTER.into(), queue: queue.clone() });
            }
        }
    }

    fn receive(&self, device: &str, message: Message, late: bool) {
        match message {
            Message::Do { player, seq, command } if player == COMPUTER => {
                self.run(device, seq, command, late);
            }
            Message::Cannot { request } => {
                lock(&self.covers).remove(&request);
                self.arrivals.failed(request);
            }
            _ => {}
        }
    }

    /// Carries out a command of a phone.
    fn run(&self, device: &str, seq: u64, mut command: Command, late: bool) {
        let mut last_skip = lock(&self.turn);
        let Some(player) = lock(&self.player).clone() else { return };
        let applies = !late && applies(&player.status(), device, last_skip.as_ref(), &command);
        let skip = applies && matches!(command, Command::Next { .. } | Command::Previous { .. });
        if applies {
            if let Command::Start { songs, .. } | Command::PlayNext { songs } | Command::Enqueue { songs } =
                &mut command
            {
                for song in songs {
                    if let SongRef::Phone(song) = song {
                        song.owner = device.to_owned();
                    }
                }
            }
            if let Err(reason) = player.run(command) {
                self.report(&reason);
            }
        }
        self.tell_queue(&*player, None);
        let status = player.status();
        if skip {
            *last_skip = Some(Skip { device: device.to_owned(), to: status.item });
        }
        if let Some(link) = lock(&self.links).get_mut(device) {
            link.seen = seq;
        }
        self.tell(status, Some(device));
    }
}

/// Whether what the person saw is still true.
fn applies(status: &Status, device: &str, last_skip: Option<&Skip>, command: &Command) -> bool {
    match command {
        Command::Next { from } | Command::Previous { from } => {
            // The same person may press again before the new song has reached their screen.
            *from == status.item
                || last_skip.is_some_and(|skip| skip.device == device && skip.to == status.item)
        }
        Command::Seek { item, .. } => *item == status.item,
        _ => true,
    }
}

/// Whether phones cannot work out `now` by themselves from what they got at `at`.
fn is_news(sent: &Status, at: Instant, now: &Status) -> bool {
    let passed = if sent.moving { at.elapsed().as_millis() as i64 } else { 0 };
    let expected = Status { position_ms: now.position_ms, ..sent.clone() };
    (sent.position_ms + passed - now.position_ms).abs() > DRIFT_MS || expected != *now
}

/// Talks to a phone until it leaves.
pub async fn serve_link(stage: Arc<Stage>, device: String, stream: impl AsyncRead + AsyncWrite) {
    let (messages, outgoing) = channel(WAITING_MESSAGES);
    let number = stage.next_number.fetch_add(1, Ordering::Relaxed);
    let players = vec![PlayerInfo { id: COMPUTER.into(), name: stage.name.clone(), kind: "computer".into() }];
    let _ = messages.try_send(Message::Players { players });
    lock(&stage.links).insert(device.clone(), Link { number, messages, seen: 0 });
    // Also when the server is stopped, which drops this task.
    let _leave = Leave { stage: stage.clone(), device: device.clone(), number };
    (stage.on_change)();
    if let Some(player) = lock(&stage.player).clone() {
        stage.tell_queue(&*player, Some(&device));
        stage.tell(player.status(), Some(&device));
    }
    link::run(stream, outgoing, |message, late| {
        let (stage, device) = (stage.clone(), device.clone());
        async move {
            // The player and the library may block.
            let _ = tokio::task::spawn_blocking(move || stage.receive(&device, message, late)).await;
        }
    })
    .await;
}

struct Leave {
    stage: Arc<Stage>,
    device: String,
    number: u64,
}

impl Drop for Leave {
    fn drop(&mut self) {
        let mut links = lock(&self.stage.links);
        if links.get(&self.device).is_some_and(|link| link.number == self.number) {
            links.remove(&self.device);
        }
        drop(links);
        (self.stage.on_change)();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn only_news_is_sent() {
        let status = Status { playing: true, moving: true, position_ms: 10_000, ..Status::default() };
        let at = Instant::now() - Duration::from_secs(5);
        let later = |position_ms| Status { position_ms, ..status.clone() };
        assert!(!is_news(&status, at, &later(15_100)));
        assert!(is_news(&status, at, &later(10_000)));
        assert!(is_news(&status, at, &Status { volume: 3.0, ..later(15_000) }));
        let waiting = Status { moving: false, ..status.clone() };
        assert!(!is_news(&waiting, at, &waiting));
    }
}
