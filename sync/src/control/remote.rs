//! The phone's side: shows the computer's player and sends it commands.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use hyper::Method;
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use music_core::Library;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::mpsc::{Sender, channel};

use super::link::{self, DEAD_AFTER, LATE_AFTER, WAITING_MESSAGES};
use super::{
    Command, Message, NowPlaying, PhoneSong, PlayerInfo, QueueItem, QueueView, SongRef, Status, Wanted,
};
use crate::connection::{Desktop, protocol};
use crate::{Error, Result};

/// How much of a song goes into one request.
const PART: usize = 512 * 1024;
/// How long the computer's music stays on screen after the connection was lost.
const REMEMBER: Duration = Duration::from_secs(60);
/// How long the connection stays after a pause while nobody looks at the app. Android takes the
/// controls off the lock screen after the same time.
const LINGER: Duration = Duration::from_secs(10 * 60);
const RETRY_AFTER: [Duration; 4] =
    [Duration::from_millis(500), Duration::from_secs(1), Duration::from_secs(3), Duration::from_secs(8)];
/// An old computer gets a new app at some point.
const RETRY_TOO_OLD: Duration = Duration::from_secs(60);

/// Where songs play that the user taps on this phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Output {
    #[default]
    Computer,
    Here,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Connection {
    /// Nobody needs it, or there is no computer.
    #[default]
    Off,
    /// The computer is not in reach. The phone keeps trying.
    Searching,
    Connected,
    /// The app on the computer cannot be controlled yet.
    TooOld,
}

/// What comes next on the computer, with the effect of commands that are still on their way.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RemoteQueue {
    /// Another one after every change.
    pub version: i64,
    pub view: QueueView,
    /// For each item, the song in the library of this phone, if it is in there.
    pub tracks: Vec<Option<i64>>,
}

/// What the phone shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RemoteState {
    pub connection: Connection,
    pub output: Output,
    /// Whether the controls on this phone are for the computer: it is the output, and it is there
    /// or was a moment ago.
    pub active: bool,
    /// The computer's player with the effect of commands that are still on their way. The position
    /// is the one of now. Also set when the output is this phone.
    pub status: Option<Status>,
    /// The current song in the library of this phone, if it is in there.
    pub track: Option<i64>,
    /// What comes after the current song. `None` if the app on the computer is too old to say.
    pub queue: Option<Arc<RemoteQueue>>,
    /// Songs of this phone are on their way to the computer, so it must stay awake.
    pub sending: bool,
    /// Something for the user to read, with a number that changes for each one.
    pub notice: Option<(u64, String)>,
}

struct Pending {
    seq: u64,
    command: Command,
    at: Instant,
}

#[derive(Default)]
struct State {
    connection: Connection,
    messages: Option<Sender<Message>>,
    /// The player that commands go to.
    player: Option<PlayerInfo>,
    status: Option<(Status, Instant)>,
    track: Option<i64>,
    /// As the computer has sent it.
    queue: Option<RemoteQueue>,
    /// With the effect of `pending`.
    shown_queue: Option<Arc<RemoteQueue>>,
    pending: Vec<Pending>,
    seq: u64,
    lost_at: Option<Instant>,
    /// What the user chose last. Kept over restarts.
    picked: Output,
    /// Differs from `picked` while the phone plays by itself.
    output: Output,
    /// This phone makes sound right now.
    playing_here: bool,
    /// The app is on screen.
    visible: bool,
    not_playing_since: Option<Instant>,
    sending: usize,
    notice: Option<(u64, String)>,
    failures: usize,
    /// Set to end the current connection and start over.
    restart: bool,
    stop: bool,
}

/// Returns false when it does not want any more.
type Listener = Box<dyn Fn(RemoteState) -> bool + Send>;

/// The remote control for the computer's player.
pub struct Remote {
    library: Arc<Library>,
    /// Exists if the user chose to play on the phone.
    here_file: PathBuf,
    state: Mutex<State>,
    wake: Condvar,
    listeners: Mutex<Vec<Listener>>,
}

impl Remote {
    pub(crate) fn new(library: Arc<Library>, dir: &Path) -> Self {
        let here_file = dir.join("play-here");
        let picked = if here_file.exists() { Output::Here } else { Output::Computer };
        let state = State { picked, output: picked, ..State::default() };
        Self {
            library,
            here_file,
            state: Mutex::new(state),
            wake: Condvar::new(),
            listeners: Mutex::default(),
        }
    }

    /// Sends the state now and after every change, from background threads, until `listener`
    /// returns false.
    pub fn listen(&self, listener: impl Fn(RemoteState) -> bool + Send + 'static) {
        let mut listeners = self.listeners.lock().unwrap_or_else(PoisonError::into_inner);
        if listener(self.state()) {
            listeners.push(Box::new(listener));
        }
    }

    pub fn state(&self) -> RemoteState {
        self.lock().shown()
    }

    /// Whether the app is on screen. Without that, the phone only stays connected while it
    /// controls music.
    pub fn set_visible(&self, visible: bool) {
        self.change(|state| {
            state.visible = visible;
            if visible {
                state.failures = 0;
            }
        });
    }

    /// The phone may have slept, and somebody looks at the controls now. Connects without delay.
    pub fn wake(&self) {
        self.change(|state| state.failures = 0);
    }

    /// Whether this phone itself makes sound. Connecting does not take over then.
    pub fn set_playing_here(&self, playing: bool) {
        let mut state = self.lock();
        if state.playing_here != playing {
            state.playing_here = playing;
            let nothing_there = state.status.as_ref().is_none_or(|(status, _)| status.song.is_none());
            if playing && (state.messages.is_none() || nothing_there) {
                // Until the next connection. The controls must not be for a computer that is gone.
                state.output = Output::Here;
            }
            drop(state);
            self.changed();
        }
    }

    /// Chooses where music plays from now on.
    pub fn pick(&self, output: Output) {
        // Only costs the user a tap after a restart.
        let _ = match output {
            Output::Here => std::fs::write(&self.here_file, ""),
            Output::Computer => std::fs::remove_file(&self.here_file),
        };
        self.change(|state| (state.picked, state.output) = (output, output));
    }

    /// Plays tracks of this phone's library on the computer, wherever they are, and picks it.
    /// `index` is into `tracks`. `moved_at` is the position if the phone was playing them already.
    /// `source` is what they are from, such as the name of an album. With `mix` it is a single song,
    /// and the computer goes on with songs like it.
    pub fn start(
        &self,
        tracks: &[i64],
        index: usize,
        moved_at: Option<Duration>,
        source: String,
        mix: bool,
    ) -> Result<()> {
        let songs = self.songs(tracks)?;
        // Songs that nobody can play are left out, which moves the ones behind them.
        let first = tracks.get(index);
        let start = songs.iter().position(|(id, _)| Some(id) == first);
        let index = match songs.get(index) {
            // The same song can be in the list twice.
            Some((id, _)) if Some(id) == first => index,
            _ => start.ok_or(Error::NotFound)?,
        };
        let songs = songs.into_iter().map(|(_, song)| song).collect();
        let position_ms = moved_at.map_or(0, |at| at.as_millis() as i64);
        self.send(Command::Start { songs, index, position_ms, moved: moved_at.is_some(), source, mix })?;
        self.pick(Output::Computer);
        Ok(())
    }

    pub fn play_next(&self, tracks: &[i64]) -> Result<()> {
        let songs = self.songs(tracks)?.into_iter().map(|(_, song)| song).collect();
        self.send(Command::PlayNext { songs })
    }

    pub fn enqueue(&self, tracks: &[i64]) -> Result<()> {
        let songs = self.songs(tracks)?.into_iter().map(|(_, song)| song).collect();
        self.send(Command::Enqueue { songs })
    }

    fn songs(&self, tracks: &[i64]) -> Result<Vec<(i64, SongRef)>> {
        let tracks = self.library.playable_elsewhere(tracks)?.into_iter().map(|t| {
            let song = match t.remote_id {
                Some(id) => SongRef::Computer(id),
                None => SongRef::Phone(PhoneSong {
                    owner: String::new(),
                    id: t.track.id,
                    version: t.version,
                    extension: extension(&t.track.path),
                    title: t.track.title,
                    artist: t.track.artist,
                    album: t.track.album,
                    duration_ms: t.track.duration_ms,
                    art_key: t.track.art_key,
                }),
            };
            (t.track.id, song)
        });
        Ok(tracks.collect())
    }

    /// Fails if the computer is not connected. A command never waits for it to come back.
    pub fn send(&self, command: Command) -> Result<()> {
        let mut state = self.lock();
        let (Some(messages), Some(player)) = (&state.messages, &state.player) else {
            return Err(Error::Unreachable);
        };
        let seq = state.seq + 1;
        let message = Message::Do { player: player.id.clone(), seq, command: command.clone() };
        messages.try_send(message).map_err(|_| Error::Unreachable)?;
        state.seq = seq;
        state.pending.push(Pending { seq, command: without_songs(command), at: Instant::now() });
        drop(state);
        self.changed();
        Ok(())
    }

    pub fn toggle(&self) -> Result<()> {
        let playing = self.lock().shown().status.is_some_and(|status| status.playing);
        self.send(if playing { Command::Pause } else { Command::Play })
    }

    pub fn next(&self) -> Result<()> {
        self.send(Command::Next { from: self.item() })
    }

    pub fn previous(&self) -> Result<()> {
        self.send(Command::Previous { from: self.item() })
    }

    pub fn seek(&self, position: Duration) -> Result<()> {
        self.send(Command::Seek { item: self.item(), position_ms: position.as_millis() as i64 })
    }

    fn item(&self) -> Option<i64> {
        self.lock().status.as_ref().and_then(|(status, _)| status.item)
    }

    /// Forgets everything about the computer, because it was replaced or unpaired.
    pub(crate) fn reset(&self) {
        self.change(|state| {
            state.lose();
            (state.status, state.track, state.player, state.lost_at) = (None, None, None, None);
            state.queue = None;
            (state.connection, state.restart, state.failures) = (Connection::Off, true, 0);
        });
    }

    pub(crate) fn stop(&self) {
        self.change(|state| state.stop = true);
    }

    /// Waits until a connection is needed. Returns false if this ends.
    pub(crate) fn wait_until_needed(&self, paired: impl Fn() -> bool) -> bool {
        let mut state = self.lock();
        loop {
            if state.stop {
                return false;
            }
            if state.needs_connection() && paired() {
                state.restart = false;
                return true;
            }
            // Also looks at what only time changes.
            let before = state.shown();
            state =
                self.wake.wait_timeout(state, Duration::from_secs(5)).unwrap_or_else(|e| e.into_inner()).0;
            if state.shown().active != before.active {
                drop(state);
                self.report();
                state = self.lock();
            }
        }
    }

    /// Waits before the next attempt, or until something changed for the better.
    pub(crate) fn wait_for_retry(&self, result: &Result<()>) {
        let too_old = matches!(result, Err(Error::NotFound));
        self.change(|state| {
            state.lose();
            state.connection = match (too_old, state.needs_connection()) {
                (true, _) => Connection::TooOld,
                (_, true) => Connection::Searching,
                _ => Connection::Off,
            };
        });
        let mut state = self.lock();
        let wait =
            if too_old { RETRY_TOO_OLD } else { RETRY_AFTER[state.failures.min(RETRY_AFTER.len() - 1)] };
        state.failures += 1;
        let (until, failures) = (Instant::now() + wait, state.failures);
        while !state.stop && !state.restart && state.failures == failures {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.wake.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Whether the running connection should go on. Also gives up on commands without an answer.
    fn go_on(&self) -> bool {
        let mut state = self.lock();
        let unanswered = state.pending.iter().any(|p| p.at.elapsed() > LATE_AFTER);
        if unanswered {
            state.pending.clear();
        }
        let go_on = state.needs_connection() && !unanswered && !state.stop && !state.restart;
        drop(state);
        if unanswered {
            self.changed();
        }
        go_on
    }

    fn connected(&self, messages: Sender<Message>) {
        self.change(|state| {
            state.connection = Connection::Connected;
            state.messages = Some(messages);
            state.output = if state.playing_here { Output::Here } else { state.picked };
            (state.seq, state.failures, state.lost_at) = (0, 0, None);
        });
    }

    fn receive(self: &Arc<Self>, message: Message, desktop: &Arc<Desktop>) {
        match message {
            Message::Players { players } => self.change(|state| {
                state.player = players.into_iter().find(|player| player.kind == "computer");
            }),
            Message::Status { player, status, seen } => {
                let track = status.song.as_ref().and_then(|song| self.track(song));
                self.change(|state| {
                    if state.player.as_ref().is_none_or(|p| p.id != player) {
                        return;
                    }
                    state.pending.retain(|pending| pending.seq > seen);
                    state.track = track;
                    state.not_playing_since = match status.playing {
                        true => None,
                        false => state.not_playing_since.or_else(|| Some(Instant::now())),
                    };
                    state.status = Some((status, Instant::now()));
                });
            }
            Message::Queue { player, queue } => {
                let tracks = queue.items.iter().map(|item| self.track(&item.song)).collect();
                self.change(|state| {
                    if state.player.as_ref().is_some_and(|p| p.id == player) {
                        state.queue = Some(RemoteQueue { version: 0, view: queue, tracks });
                    }
                });
            }
            Message::Failed { reason, .. } => self.notify(reason),
            Message::Played { id, at } => drop(self.library.record_play(id, at)),
            Message::Want { request, offset, what } => {
                let (remote, desktop) = (self.clone(), desktop.clone());
                tokio::spawn(async move { remote.supply(&desktop, request, offset, what).await });
            }
            _ => {}
        }
    }

    fn notify(&self, text: String) {
        self.change(|state| {
            let number = state.notice.as_ref().map_or(1, |(number, _)| number + 1);
            state.notice = Some((number, text));
        });
    }

    fn track(&self, song: &NowPlaying) -> Option<i64> {
        match &song.owner {
            None => self.library.track_from_desktop(song.id).ok()?,
            Some(owner) if Some(owner) == self.library.device_id().ok().as_ref() => Some(song.id),
            Some(_) => None,
        }
    }

    /// Hands a song or a cover of this phone to the computer.
    async fn supply(&self, desktop: &Desktop, request: u64, offset: u64, what: Wanted) {
        self.change(|state| state.sending += 1);
        let path = match what {
            Wanted::Song(id) => {
                let track = self.library.tracks(&[id]).ok().and_then(|mut tracks| tracks.pop());
                track.map(|track| PathBuf::from(track.path))
            }
            Wanted::Cover(key) if crate::server::is_cover_key(&key) => Some(self.library.cover_path(&key)),
            Wanted::Cover(_) => None,
        };
        let sent = match path {
            Some(path) => send_file(desktop, request, offset, &path).await,
            None => Err(Error::NotFound),
        };
        // When the connection is the problem, the computer asks again.
        if matches!(sent, Err(Error::Io(_) | Error::NotFound))
            && let Some(messages) = self.lock().messages.clone()
        {
            let _ = messages.try_send(Message::Cannot { request });
        }
        self.change(|state| state.sending -= 1);
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.lock());
        self.changed();
    }

    fn changed(&self) {
        self.lock().show_queue();
        self.wake.notify_all();
        self.report();
    }

    fn report(&self) {
        // The state is read under the lock, so that an older one never arrives last.
        let mut listeners = self.listeners.lock().unwrap_or_else(PoisonError::into_inner);
        listeners.retain(|listener| listener(self.state()));
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn lose(&mut self) {
        if self.messages.take().is_some() {
            self.lost_at = Some(Instant::now());
            // Freezes the position where it was last known.
            if let Some((status, at)) = &mut self.status {
                (*status, *at) = (at_now(status, *at), Instant::now());
                status.moving = false;
            }
        }
        self.pending.clear();
    }

    /// The output is the computer, and it is there or was a moment ago.
    fn active(&self) -> bool {
        self.output == Output::Computer
            && (self.messages.is_some() || self.lost_at.is_some_and(|at| at.elapsed() < REMEMBER))
    }

    fn needs_connection(&self) -> bool {
        let controls = self.active() && self.status.is_some();
        self.visible || controls && self.not_playing_since.is_none_or(|since| since.elapsed() < LINGER)
    }

    /// Brings `shown_queue` up to date.
    fn show_queue(&mut self) {
        let Some(mut queue) = self.queue.clone() else {
            self.shown_queue = None;
            return;
        };
        self.pending.iter().for_each(|pending| predict_queue(&mut queue, &pending.command));
        let last = self.shown_queue.as_ref();
        queue.version = last.map_or(1, |last| last.version);
        if last.is_some_and(|last| **last != queue) {
            queue.version += 1;
        } else if last.is_some() {
            return;
        }
        self.shown_queue = Some(Arc::new(queue));
    }

    fn shown(&self) -> RemoteState {
        let status = self.status.as_ref().map(|(status, at)| {
            let mut status = at_now(status, *at);
            self.pending.iter().for_each(|pending| predict(&mut status, pending));
            status
        });
        RemoteState {
            connection: self.connection,
            output: self.output,
            active: self.active(),
            status,
            track: self.track,
            queue: self.shown_queue.clone(),
            sending: self.sending > 0,
            notice: self.notice.clone(),
        }
    }
}

fn at_now(status: &Status, at: Instant) -> Status {
    let passed = if status.moving { at.elapsed().as_millis() as i64 } else { 0 };
    let end = status.song.as_ref().map_or(i64::MAX, |song| song.duration_ms.max(status.position_ms));
    Status { position_ms: (status.position_ms + passed).min(end), ..status.clone() }
}

/// Shows the effect of a command before the computer has answered.
fn predict(status: &mut Status, Pending { command, at, .. }: &Pending) {
    match command {
        Command::Play => status.playing = true,
        Command::Pause => (status.playing, status.moving) = (false, false),
        Command::Seek { item, position_ms } if *item == status.item => {
            let passed = if status.moving { at.elapsed().as_millis() as i64 } else { 0 };
            status.position_ms = position_ms + passed;
        }
        Command::SetVolume { volume } => status.volume = *volume,
        Command::SetMuted { muted } => status.muted = *muted,
        Command::SetShuffle { shuffle } => status.shuffle = *shuffle,
        Command::SetRepeat { repeat } => status.repeat = *repeat,
        // Only the computer knows what comes next.
        _ => {}
    }
}

/// The same for what comes next. The command may already be part of `queue`.
fn predict_queue(queue: &mut RemoteQueue, command: &Command) {
    let RemoteQueue { view, tracks, .. } = queue;
    let find = |items: &[QueueItem], id: i64| items.iter().position(|item| item.item == id);
    match command {
        Command::JumpTo { item } => {
            if let Some(index) = find(&view.items, *item) {
                view.items.drain(..=index);
                tracks.drain(..=index);
                view.own = view.own.saturating_sub(index + 1);
            }
        }
        Command::Remove { item } => {
            if let Some(index) = find(&view.items, *item) {
                view.items.remove(index);
                tracks.remove(index);
                view.own -= usize::from(index < view.own);
            }
        }
        Command::Move { item, after } => {
            let Some(from) = find(&view.items, *item) else { return };
            let (moved, track) = (view.items.remove(from), tracks.remove(from));
            // The current song is not in the list.
            let mut to = find(&view.items, *after).map_or(0, |index| index + 1);
            if from < view.own {
                to = to.min(view.own - 1);
            } else if to < view.own || view.own == 0 && to == 0 {
                view.own += 1;
            }
            view.items.insert(to, moved);
            tracks.insert(to, track);
        }
        Command::SetMixFilter { filter } => view.filter = *filter,
        _ => {}
    }
}

/// The songs are not needed after sending, and there can be thousands.
fn without_songs(mut command: Command) -> Command {
    if let Command::Start { songs, .. } | Command::PlayNext { songs } | Command::Enqueue { songs } =
        &mut command
    {
        *songs = Vec::new();
    }
    command
}

fn extension(path: &str) -> String {
    let extension = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or_default();
    extension.to_ascii_lowercase()
}

async fn send_file(desktop: &Desktop, request: u64, mut offset: u64, path: &Path) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Answer {
        next: Option<u64>,
    }
    let mut file = tokio::fs::File::open(path).await?;
    let size = file.metadata().await?.len();
    loop {
        let mut part = vec![0; PART.min(size.saturating_sub(offset) as usize)];
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        file.read_exact(&mut part).await?;
        let target = format!("/v1/parts/{request}?offset={offset}&size={size}");
        let answer = desktop.send(Method::POST, &target, &[], Bytes::from(part)).await?;
        let answer = crate::connection::read(answer).await?;
        match serde_json::from_slice::<Answer>(&answer).map_err(protocol)?.next {
            Some(next) => offset = next,
            None => return Ok(()),
        }
    }
}

/// Connects to the computer and stays until the connection breaks or nobody needs it.
pub async fn run_link(remote: &Arc<Remote>, desktop: &Arc<Desktop>) -> Result<()> {
    if remote.lock().connection != Connection::Connected {
        remote.change(|state| state.connection = Connection::Searching);
    }
    let stream: TokioIo<Upgraded> = desktop.open_control().await?;
    let (messages, outgoing) = channel(WAITING_MESSAGES);
    remote.connected(messages);
    let talk = link::run(stream, outgoing, |message, _| {
        remote.receive(message, desktop);
        std::future::ready(())
    });
    let watch = async {
        while remote.go_on() {
            let before = SystemTime::now();
            tokio::time::sleep(Duration::from_millis(250)).await;
            if before.elapsed().unwrap_or_default() > DEAD_AFTER {
                // The phone slept for so long that the computer has given up on it.
                break;
            }
        }
    };
    tokio::select! {
        () = talk => {}
        () = watch => {}
    }
    Ok(())
}
