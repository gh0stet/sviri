//! Drives libmpv from the queue on a background thread.
//!
//! libmpv's playlist holds the current track and the one after it, nothing more. libmpv needs
//! the next track early to join the two without a gap. The queue stays the single source of
//! truth for everything beyond that.

use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::aac;
use crate::error::{Error, Result};
use crate::gain::{ReplayGain, Tags};
use crate::mpv::{EndReason, EntryId, Mpv, MpvEvent};
use crate::queue::{Item, ItemId, Queue, Removed, Repeat, Snapshot};
use crate::stream::{OpenStream, STREAM_PREFIX};

/// "Previous" restarts the song when it has played for longer than this.
const RESTART_AFTER: Duration = Duration::from_secs(3);

/// How long to wait for libmpv to close a file. It normally takes a few milliseconds.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Default)]
pub struct Config {
    /// Full path of the libmpv library. By default it is looked for next to the program on
    /// Windows, in the app bundle's `Frameworks` on macOS, and in the system on Linux.
    pub library: Option<PathBuf>,
    /// The name shown in the system's volume mixer.
    pub app_name: Option<String>,
    /// Extra libmpv options, applied last. Meant for tests and troubleshooting.
    pub mpv_options: Vec<(String, String)>,
    /// Supplies songs that are not files. Without it, paths with [`STREAM_PREFIX`] are refused.
    pub streams: Option<OpenStream>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// A snapshot of the player. Cheap to take, so it can be polled on every frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub state: State,
    /// The selected item, also while stopped.
    pub current: Option<Item>,
    pub position: Duration,
    /// `None` for a moment while a track is being opened.
    pub duration: Option<Duration>,
    /// 0 to 100, on a curve that sounds even to the ear.
    pub volume: f64,
    pub muted: bool,
    pub repeat: Repeat,
    pub shuffle: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// State, volume, repeat, shuffle or the current item changed. See [`Player::status`].
    StatusChanged,
    /// The items or their order changed. See [`Player::queue`].
    QueueChanged,
    TrackStarted(Item),
    /// `completed` is true when the track played to its end, not when it was skipped.
    TrackEnded {
        item: Item,
        completed: bool,
    },
    /// The file is missing, damaged or not audio. The player moves on to the next one.
    TrackFailed {
        item: Item,
        reason: String,
    },
    /// The sound device could not be opened. Playback stopped on the current track.
    OutputFailed {
        reason: String,
    },
    /// The last track ended and nothing repeats.
    QueueEnded,
}

/// A sound device, as listed by [`Player::devices`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Pass this to [`Output::device`]. Stable across restarts.
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Output {
    /// `None` follows the system default.
    pub device: Option<String>,
    /// Bypasses the system mixer (WASAPI exclusive mode). Other apps go silent meanwhile.
    pub exclusive: bool,
}

/// The player. Dropping it stops playback.
pub struct Player {
    tasks: Sender<Message>,
    shared: Arc<Mutex<Shared>>,
    next_id: AtomicU64,
    /// Whether paths with [`STREAM_PREFIX`] can be played.
    streams: bool,
    thread: Option<JoinHandle<()>>,
}

struct Shared {
    status: Status,
    queue: Arc<[Item]>,
    own: usize,
}

type Task = Box<dyn FnOnce(&mut Engine) + Send>;

enum Message {
    Do(Task),
    MpvEvents,
    Quit,
}

impl Player {
    /// Starts the player. Events stop when the player is dropped.
    pub fn new(config: Config) -> Result<(Self, Receiver<Event>)> {
        let library = match config.library {
            Some(path) => path,
            None => default_library()?,
        };
        let mut options: Vec<(String, String)> =
            OPTIONS.iter().map(|&(name, value)| (name.into(), value.into())).collect();
        if let Some(name) = config.app_name {
            // Windows shows the title, which would otherwise be "song.mp3 - mpv".
            options.push(("title".into(), name.clone()));
            options.push(("audio-client-name".into(), name));
        }
        options.extend(config.mpv_options);
        let mut mpv = Mpv::start(&library, &options)?;
        let streams = config.streams.is_some();
        if let Some(open) = config.streams {
            mpv.serve_streams(open)?;
        }

        let (tasks, inbox) = channel();
        let (events, event_receiver) = channel();
        let wakeup = tasks.clone();
        mpv.on_wakeup(move || {
            // The engine is gone only while shutting down.
            let _ = wakeup.send(Message::MpvEvents);
        });
        let shared = Arc::new(Mutex::new(Shared {
            status: Status {
                state: State::Stopped,
                current: None,
                position: Duration::ZERO,
                duration: None,
                volume: 100.0,
                muted: false,
                repeat: Repeat::Off,
                shuffle: false,
            },
            queue: Arc::new([]),
            own: 0,
        }));
        let engine = Engine {
            mpv,
            queue: Queue::default(),
            playing: None,
            upcoming: None,
            opened: false,
            seeking: false,
            paused: false,
            start_at: None,
            reopened: None,
            failures: 0,
            gain: ReplayGain::default(),
            shared: shared.clone(),
            events,
        };
        let thread = std::thread::Builder::new().name("player".into()).spawn(move || engine.run(inbox))?;
        let player = Self { tasks, shared, next_id: AtomicU64::new(0), streams, thread: Some(thread) };
        Ok((player, event_receiver))
    }

    pub fn status(&self) -> Status {
        lock(&self.shared).status.clone()
    }

    /// The queue in the order it plays.
    pub fn queue(&self) -> Arc<[Item]> {
        lock(&self.shared).queue.clone()
    }

    /// The queue, and how many items at its start are not from autoplay.
    pub fn queue_and_own(&self) -> (Arc<[Item]>, usize) {
        let shared = lock(&self.shared);
        (shared.queue.clone(), shared.own)
    }

    /// Adds what is to play after the user's own items. The queue keeps these behind everything that
    /// is added in other ways.
    pub fn add_autoplay(&self, paths: Vec<PathBuf>) -> Result<Vec<ItemId>> {
        self.add(paths, |engine, items| {
            engine.queue.add_autoplay(items);
            engine.queue_changed();
        })
    }

    pub fn clear_autoplay(&self) {
        self.run(|engine| {
            engine.queue.clear_autoplay();
            engine.queue_changed();
        });
    }

    /// Makes an item from autoplay the last of the user's own.
    pub fn keep(&self, id: ItemId) {
        self.run(move |engine| {
            engine.queue.keep(id);
            engine.queue_changed();
        });
    }

    /// Replaces the queue and plays from index `start`.
    pub fn play_all(&self, paths: Vec<PathBuf>, start: usize) -> Result<Vec<ItemId>> {
        self.replace(paths, start, true)
    }

    /// Replaces the queue without playing. Follow with [`Player::seek`] to start somewhere else
    /// than at the beginning. To continue the last session, see [`Player::restore`].
    pub fn load(&self, paths: Vec<PathBuf>, start: usize) -> Result<Vec<ItemId>> {
        self.replace(paths, start, false)
    }

    fn replace(&self, paths: Vec<PathBuf>, start: usize, play: bool) -> Result<Vec<ItemId>> {
        self.add(paths, move |engine, items| {
            engine.unload();
            engine.queue.replace(items, start);
            engine.queue_changed();
            if play {
                engine.play_current(false);
            }
        })
    }

    /// Everything about the queue that is worth keeping for the next session. Unlike most
    /// methods this waits for the answer, so changes made just before are in it.
    pub fn snapshot(&self) -> Snapshot {
        self.ask(|engine| engine.queue.snapshot()).unwrap_or_default()
    }

    /// Puts back a queue from an earlier session, stopped at `position` in the current track.
    /// `paths`, `shuffle` and `current` are the parts of a [`Snapshot`].
    pub fn restore(
        &self,
        paths: Vec<PathBuf>,
        shuffle: Option<Vec<usize>>,
        current: usize,
        position: Duration,
    ) -> Result<Vec<ItemId>> {
        self.add(paths, move |engine, items| {
            engine.unload();
            engine.queue.restore(Snapshot { items, shuffle, current: Some(current), autoplay: Vec::new() });
            engine.seek(position);
            engine.queue_changed();
        })
    }

    /// Closes the file at `path` while `work` runs, then continues where it was. Windows does not
    /// let a file be replaced while it is open. Returns `None` without running `work` if the
    /// player does not have the file open.
    ///
    /// Waits for `work`, and the music is silent meanwhile if it is the current track.
    pub fn with_released<T>(&self, path: &Path, work: impl FnOnce() -> T) -> Option<T> {
        let path = path.to_owned();
        let (released, is_released) = channel();
        let (done, is_done) = channel::<()>();
        self.run(move |engine| {
            let Some(resume) = engine.release(&path) else { return };
            let _ = released.send(());
            // Nothing can reopen the file in the meantime, because this is the only thread that
            // opens files. Ends with an error if `work` panicked, which is fine too.
            let _ = is_done.recv();
            engine.reopen(resume);
        });
        is_released.recv().ok()?;
        let result = work();
        let _ = done.send(());
        Some(result)
    }

    /// Replaces the queue and starts at `position` of the item at index `start`. When shuffle is on
    /// it is turned off, because the order is the one that somebody else is listening to.
    pub fn take_over(
        &self,
        paths: Vec<PathBuf>,
        start: usize,
        position: Duration,
        play: bool,
    ) -> Result<Vec<ItemId>> {
        self.add(paths, move |engine, items| {
            engine.unload();
            engine.queue.restore(Snapshot { items, current: Some(start), ..Default::default() });
            engine.seek(position);
            if play {
                engine.resume_current(false);
            }
            engine.queue_changed();
        })
    }

    pub fn append(&self, paths: Vec<PathBuf>) -> Result<Vec<ItemId>> {
        self.add(paths, |engine, items| {
            engine.queue.append(items);
            engine.queue_changed();
        })
    }

    /// Inserts right after the current item.
    pub fn insert_next(&self, paths: Vec<PathBuf>) -> Result<Vec<ItemId>> {
        self.add(paths, |engine, items| {
            engine.queue.insert_next(items);
            engine.queue_changed();
        })
    }

    /// Fails without changing the queue if any path is unusable.
    fn add(
        &self,
        paths: Vec<PathBuf>,
        then: impl FnOnce(&mut Engine, Vec<Item>) + Send + 'static,
    ) -> Result<Vec<ItemId>> {
        paths.iter().try_for_each(|path| match is_stream(path) && !self.streams {
            true => Err(Error::UnsupportedPath(path.clone())),
            false => mpv_path(path).map(drop),
        })?;
        let first = self.next_id.fetch_add(paths.len() as u64, Ordering::Relaxed);
        let items: Vec<Item> = (first..).zip(paths).map(|(id, path)| Item::new(id, path)).collect();
        let ids = items.iter().map(|item| item.id).collect();
        self.run(move |engine| then(engine, items));
        Ok(ids)
    }

    /// Removes an item. Removing the current one moves on to the next. Like every method that
    /// takes an id, this ignores ids that are no longer in the queue.
    pub fn remove(&self, id: ItemId) {
        self.run(move |engine| {
            match engine.queue.remove(id) {
                Removed::Nothing => return,
                Removed::Other => {}
                Removed::Current if engine.playing.is_some() => engine.play_current(engine.paused),
                Removed::Current | Removed::LastPlaying => engine.unload(),
            }
            engine.queue_changed();
        });
    }

    /// Moves an item to `index` in [`Player::queue`].
    pub fn move_to(&self, id: ItemId, index: usize) {
        self.run(move |engine| {
            engine.queue.move_to(id, index);
            engine.queue_changed();
        });
    }

    pub fn clear(&self) {
        self.run(|engine| {
            engine.unload();
            engine.queue.replace(Vec::new(), 0);
            engine.queue_changed();
        });
    }

    /// Plays an item that is already in the queue.
    pub fn jump_to(&self, id: ItemId) {
        self.run(move |engine| {
            if engine.queue.select(id) {
                engine.play_current(false);
                engine.publish_queue();
            }
        });
    }

    /// Resumes, or starts the current item when stopped.
    pub fn play(&self) {
        self.run(|engine| match engine.playing {
            Some(_) => engine.set_paused(false),
            None => engine.resume_current(false),
        });
    }

    pub fn pause(&self) {
        self.run(|engine| engine.set_paused(true));
    }

    pub fn toggle(&self) {
        self.run(|engine| match engine.playing {
            Some(_) => engine.set_paused(!engine.paused),
            None => engine.resume_current(false),
        });
    }

    /// Stops and releases the sound device. The current item stays selected.
    pub fn stop(&self) {
        self.run(|engine| {
            engine.unload();
            engine.publish();
        });
    }

    /// Skips to the next item and stays paused if paused. At the end of the queue it stops.
    pub fn next(&self) {
        self.run(|engine| {
            let moved = engine.queue.skip_next();
            engine.after_skip(moved);
        });
    }

    /// Restarts the song, or goes to the one before it during the first three seconds.
    pub fn previous(&self) {
        self.run(|engine| {
            let position = lock(&engine.shared).status.position;
            if position <= RESTART_AFTER && engine.queue.skip_previous() {
                engine.after_skip(true);
            } else {
                engine.seek(Duration::ZERO);
            }
        });
    }

    /// Seeks in the current item. While stopped, it sets where [`Player::play`] starts.
    pub fn seek(&self, position: Duration) {
        self.run(move |engine| engine.seek(position));
    }

    /// 0 to 100.
    pub fn set_volume(&self, volume: f64) {
        let volume = if volume.is_finite() { volume.clamp(0.0, 100.0) } else { return };
        self.run(move |engine| {
            engine.set("volume", &volume.to_string());
            lock(&engine.shared).status.volume = volume;
            engine.publish();
        });
    }

    pub fn set_muted(&self, muted: bool) {
        self.run(move |engine| {
            engine.set("mute", yes_no(muted));
            lock(&engine.shared).status.muted = muted;
            engine.publish();
        });
    }

    pub fn set_repeat(&self, repeat: Repeat) {
        self.run(move |engine| {
            engine.queue.set_repeat(repeat);
            engine.queue_changed();
        });
    }

    /// Turning shuffle on keeps the current item and shuffles the rest behind it. Turning it off
    /// restores the original order.
    pub fn set_shuffle(&self, shuffle: bool) {
        self.run(move |engine| {
            engine.queue.set_shuffle(shuffle);
            engine.queue_changed();
        });
    }

    pub fn set_replay_gain(&self, gain: ReplayGain) {
        self.run(move |engine| {
            engine.gain = gain;
            if engine.opened {
                engine.apply_gain();
            }
        });
    }

    pub fn set_output(&self, output: Output) {
        self.run(move |engine| {
            engine.set("audio-exclusive", yes_no(output.exclusive));
            engine.set("audio-device", output.device.as_deref().unwrap_or("auto"));
        });
    }

    /// Lists the sound devices. Unlike the other methods this waits for the answer.
    pub fn devices(&self) -> Vec<Device> {
        self.ask(|engine| engine.devices()).unwrap_or_default()
    }

    /// Waits for an answer from the engine. `None` if it is dead, see [`Player::run`].
    fn ask<T: Send + 'static>(&self, question: impl FnOnce(&mut Engine) -> T + Send + 'static) -> Option<T> {
        let (reply, answer) = channel();
        self.run(move |engine| {
            // The caller is blocked in `recv`, so it is there to take the reply.
            let _ = reply.send(question(engine));
        });
        answer.recv().ok()
    }

    fn run(&self, task: impl FnOnce(&mut Engine) + Send + 'static) {
        // Fails only if the engine thread panicked. The player is dead then, and the panic has
        // already been reported.
        let _ = self.tasks.send(Message::Do(Box::new(task)));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tasks.send(Message::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A queue item that libmpv has in its playlist.
struct Loaded {
    entry: EntryId,
    item: Item,
}

/// How to continue after [`Engine::release`].
struct Resume {
    item: Item,
    position: Duration,
}

struct Engine {
    mpv: Mpv,
    queue: Queue,
    /// `None` while stopped.
    playing: Option<Loaded>,
    /// What libmpv plays after `playing`.
    upcoming: Option<Loaded>,
    /// Whether the tags of `playing` have been read, which is when seeking starts to work.
    opened: bool,
    /// Until libmpv is there, it still reports positions from before the jump.
    seeking: bool,
    paused: bool,
    /// Where the next file to open starts, if not at the beginning.
    start_at: Option<Duration>,
    /// An entry that continues a track after [`Player::with_released`], not a new start.
    reopened: Option<EntryId>,
    /// Tracks that failed in a row.
    failures: usize,
    gain: ReplayGain,
    shared: Arc<Mutex<Shared>>,
    events: Sender<Event>,
}

impl Engine {
    fn run(mut self, inbox: Receiver<Message>) {
        for message in inbox {
            match message {
                Message::Do(task) => task(&mut self),
                Message::MpvEvents => {
                    while let Some(event) = self.mpv.poll() {
                        self.handle(event);
                    }
                }
                Message::Quit => return,
            }
        }
    }

    fn handle(&mut self, event: MpvEvent) {
        match event {
            MpvEvent::Started(entry) => self.started(entry),
            MpvEvent::Ended(entry, reason) => self.ended(entry, reason),
            MpvEvent::Hook(id) => {
                self.opening();
                self.mpv.resume_hook(id);
            }
            // Keeps the old position between tracks, where libmpv briefly has none.
            MpvEvent::Position(Some(seconds)) if self.opened && !self.seeking => {
                lock(&self.shared).status.position = to_duration(seconds);
            }
            MpvEvent::Restarted => self.seeking = false,
            MpvEvent::Duration(Some(seconds)) if self.opened => {
                lock(&self.shared).status.duration = Some(to_duration(seconds));
            }
            MpvEvent::Position(_) | MpvEvent::Duration(_) | MpvEvent::Other => {}
        }
    }

    fn started(&mut self, entry: EntryId) {
        if self.upcoming.as_ref().is_some_and(|next| next.entry == entry) {
            // libmpv moved on by itself. `ended` has already reported the previous track.
            self.playing = self.upcoming.take();
            self.queue.advance_after_end();
            self.command(&[c"playlist-remove", c"0"]);
            self.publish_queue();
            self.prepare_next();
        }
        let Some(playing) = self.playing.as_ref().filter(|playing| playing.entry == entry) else {
            return;
        };
        let item = playing.item.clone();
        self.opened = false;
        self.seeking = false;
        {
            let mut shared = lock(&self.shared);
            shared.status.position = self.start_at.unwrap_or_default();
            shared.status.duration = None;
        }
        self.publish();
        if self.reopened.take() != Some(entry) {
            self.emit(Event::TrackStarted(item));
        }
    }

    /// Called while libmpv waits between reading a file's tags and decoding it.
    fn opening(&mut self) {
        self.opened = true;
        // The change was announced before now if libmpv had already opened the file in advance.
        lock(&self.shared).status.duration = self.mpv.get_f64("duration").map(to_duration);
        self.apply_gain();
        if let Some(end) = aac::end(&self.mpv) {
            self.set("file-local-options/end", &format!("{end:.7}"));
        }
        if let Some(position) = self.start_at.take() {
            self.seeking = true;
            self.set("file-local-options/start", &seconds(position));
        }
    }

    fn ended(&mut self, entry: EntryId, reason: EndReason) {
        // Tracks that the player itself stopped are reported by `unload`.
        let Some(playing) = self.playing.as_ref().filter(|playing| playing.entry == entry) else {
            return;
        };
        let item = playing.item.clone();
        match reason {
            EndReason::Finished | EndReason::Stopped => {
                self.failures = 0;
                let completed = reason == EndReason::Finished;
                self.emit(Event::TrackEnded { item, completed });
            }
            EndReason::NoOutput(reason) => {
                // Not the file's fault, and every other file would fail the same way.
                self.forget_loaded();
                self.publish();
                self.emit(Event::OutputFailed { reason });
                return;
            }
            EndReason::Failed(reason) => {
                self.failures += 1;
                let again = self.upcoming.as_ref().is_some_and(|next| next.item.id == item.id);
                self.emit(Event::TrackFailed { item, reason });
                if again || self.failures >= self.queue.items().len() {
                    // Nothing in the queue plays. Without this, repeat would spin forever.
                    self.finish();
                    return;
                }
            }
        }
        if self.upcoming.is_none() {
            self.finish();
        }
    }

    /// Loads the current item from its beginning. Reports the interrupted track, if any.
    fn play_current(&mut self, paused: bool) {
        self.start_at = None;
        self.resume_current(paused);
    }

    /// Loads the current item, starting where the last `seek` while stopped pointed.
    fn resume_current(&mut self, paused: bool) {
        let start_at = self.start_at.take();
        self.unload();
        let Some(item) = self.queue.current().cloned() else {
            self.publish();
            return;
        };
        self.start_at = start_at;
        self.failures = 0;
        self.paused = paused;
        self.set("pause", yes_no(paused));
        self.playing = self.load(item, c"replace");
        self.prepare_next();
        self.publish();
    }

    /// Hands libmpv the item that follows the current one, if it does not have it yet.
    fn prepare_next(&mut self) {
        if self.playing.is_none() {
            return;
        }
        let next = self.queue.after_end();
        let loaded = self.upcoming.as_ref().map(|loaded| loaded.item.id);
        if next.as_ref().map(|item| item.id) == loaded {
            return;
        }
        let outdated = self.upcoming.take();
        // Added before the old one is removed, and started if libmpv has just run out, so there
        // is always something to continue with.
        self.upcoming = next.and_then(|item| self.load(item, c"append-play"));
        if let Some(outdated) = outdated {
            let count = self.mpv.get_i64("playlist-count").unwrap_or(0);
            let index =
                (0..count).find(|i| self.mpv.get_i64(&format!("playlist/{i}/id")) == Some(outdated.entry));
            if let Some(index) = index {
                let index = CString::new(index.to_string()).unwrap_or_default();
                self.command(&[c"playlist-remove", &index]);
            }
        }
    }

    fn load(&mut self, item: Item, mode: &CStr) -> Option<Loaded> {
        // `Player::add` has checked the path.
        let path = mpv_path(&item.path).ok()?;
        self.mpv.command(&[c"loadfile", &path, mode]).ok()?;
        // Nothing else adds entries, so the last one is ours.
        let last = self.mpv.get_i64("playlist-count")? - 1;
        let entry = self.mpv.get_i64(&format!("playlist/{last}/id"))?;
        Some(Loaded { entry, item })
    }

    /// Stops playback and reports the interrupted track.
    fn unload(&mut self) {
        if let Some(playing) = self.forget_loaded() {
            self.emit(Event::TrackEnded { item: playing.item, completed: false });
        }
    }

    /// Closes the file at `path`, or returns `None` if it is not open.
    fn release(&mut self, path: &Path) -> Option<Resume> {
        let loaded = [&self.playing, &self.upcoming];
        if !loaded.into_iter().flatten().any(|loaded| *loaded.item.path == *path) {
            return None;
        }
        let position = self.start_at.unwrap_or_else(|| lock(&self.shared).status.position);
        let Loaded { item, .. } = self.forget_loaded()?;
        // libmpv keeps a file that it has opened in advance, even when stopped. It lets go of it
        // when it opens something else, so give it something empty. This always fails to play.
        self.command(&[c"loadfile", c"null://", c"replace"]);
        let empty = self.mpv.get_i64("playlist/0/id");
        let deadline = Instant::now() + CLOSE_TIMEOUT;
        while Instant::now() < deadline {
            match self.mpv.poll() {
                Some(MpvEvent::Ended(ended, _)) if Some(ended) == empty => break,
                Some(event) => self.handle(event),
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        // What was handled above may have belonged to the closed file.
        self.opened = false;
        self.start_at = None;
        Some(Resume { item, position })
    }

    fn reopen(&mut self, Resume { item, position }: Resume) {
        self.start_at = Some(position);
        lock(&self.shared).status.position = position;
        self.playing = self.load(item, c"replace");
        self.reopened = self.playing.as_ref().map(|loaded| loaded.entry);
        self.prepare_next();
        self.publish();
    }

    fn forget_loaded(&mut self) -> Option<Loaded> {
        self.command(&[c"stop"]);
        self.upcoming = None;
        self.opened = false;
        self.start_at = None;
        let mut shared = lock(&self.shared);
        shared.status.position = Duration::ZERO;
        shared.status.duration = None;
        self.playing.take()
    }

    /// The queue has run out. The next `play` starts over.
    fn finish(&mut self) {
        self.forget_loaded();
        self.queue.rewind();
        self.publish();
        self.emit(Event::QueueEnded);
    }

    fn after_skip(&mut self, moved: bool) {
        if !moved {
            self.unload();
            self.queue.rewind();
            self.publish();
        } else if self.playing.is_some() {
            self.play_current(self.paused);
        } else {
            self.start_at = None;
            lock(&self.shared).status.position = Duration::ZERO;
            self.publish();
        }
        // Skipping past the end while shuffled starts a new order.
        self.publish_queue();
    }

    fn seek(&mut self, position: Duration) {
        lock(&self.shared).status.position = position;
        if self.opened {
            let target = CString::new(seconds(position)).unwrap_or_default();
            self.seeking = self.mpv.command(&[c"seek", &target, c"absolute+exact"]).is_ok();
        } else {
            self.start_at = Some(position);
        }
    }

    fn set_paused(&mut self, paused: bool) {
        if self.playing.is_some() {
            self.paused = paused;
            self.set("pause", yes_no(paused));
            self.publish();
        }
    }

    fn apply_gain(&mut self) {
        let filter = self
            .gain
            .factor(&Tags::read(&self.mpv))
            .map_or(String::new(), |factor| format!("lavfi=[volume=volume={factor:.6}:precision=float]"));
        self.set("file-local-options/af", &filter);
    }

    fn devices(&self) -> Vec<Device> {
        let count = self.mpv.get_i64("audio-device-list/count").unwrap_or(0);
        (0..count)
            .filter_map(|i| {
                let id = self.mpv.get_string(&format!("audio-device-list/{i}/name"))?;
                let name = self.mpv.get_string(&format!("audio-device-list/{i}/description"))?;
                Some(Device { id, name })
            })
            .collect()
    }

    fn queue_changed(&mut self) {
        self.prepare_next();
        self.publish();
        self.publish_queue();
    }

    fn publish_queue(&self) {
        let changed = {
            let mut shared = lock(&self.shared);
            let changed = *shared.queue != *self.queue.items() || shared.own != self.queue.own();
            if changed {
                shared.queue = self.queue.items().into();
                shared.own = self.queue.own();
            }
            changed
        };
        if changed {
            self.emit(Event::QueueChanged);
        }
    }

    /// Copies the engine's state to where [`Player::status`] reads it.
    fn publish(&self) {
        {
            let status = &mut lock(&self.shared).status;
            status.state = match (&self.playing, self.paused) {
                (None, _) => State::Stopped,
                (Some(_), true) => State::Paused,
                (Some(_), false) => State::Playing,
            };
            status.current = self.queue.current().cloned();
            status.repeat = self.queue.repeat();
            status.shuffle = self.queue.shuffled();
        }
        self.emit(Event::StatusChanged);
    }

    fn emit(&self, event: Event) {
        // The app may have dropped its receiver because it does not need events.
        let _ = self.events.send(event);
    }

    /// For commands whose failure has no consequence, such as seeking in a file that just ended.
    fn command(&self, args: &[&CStr]) {
        let _ = self.mpv.command(args);
    }

    /// For properties that exist in every libmpv. A bad device name is reported as a failure to
    /// open the output.
    fn set(&self, name: &str, value: &str) {
        let _ = self.mpv.set(name, value);
    }
}

/// Applied before libmpv starts.
pub(crate) const OPTIONS: &[(&str, &str)] = &[
    ("idle", "yes"),
    // Audio only. Covers come from the library.
    ("vid", "no"),
    ("sid", "no"),
    ("audio-display", "no"),
    ("volume-max", "100"),
    // Joins tracks of the same format without touching the samples. When the format changes the
    // device is reopened, which keeps every file at its own quality.
    ("gapless-audio", "weak"),
    ("prefetch-playlist", "yes"),
    // The engine does this itself, see gain.rs.
    ("replaygain", "no"),
    // Never read the user's mpv setup or run scripts from it.
    ("config", "no"),
    ("terminal", "no"),
    ("input-default-bindings", "no"),
    // A file must never make the player open other files or go online: no playlists, no
    // references to other files, no lookalikes from the same folder.
    ("demuxer", "lavf"),
    ("access-references", "no"),
    ("audio-file-auto", "no"),
    ("sub-auto", "no"),
    ("cover-art-auto", "no"),
];

pub(crate) fn default_library() -> Result<PathBuf> {
    if cfg!(target_os = "linux") {
        return Ok("libmpv.so.2".into());
    }
    // A full path, so that no library of the same name elsewhere can take its place.
    let mut path = std::env::current_exe()?;
    path.pop();
    path.push(match cfg!(target_os = "macos") {
        true => "../Frameworks/libmpv.2.dylib",
        false => "libmpv-2.dll",
    });
    Ok(path)
}

pub(crate) fn is_stream(path: &Path) -> bool {
    path.to_str().is_some_and(|path| path.starts_with(STREAM_PREFIX))
}

/// Checks and converts a path. It must be absolute, because libmpv reads `http://…` and similar
/// as instructions to go elsewhere, and an absolute path can never look like that.
pub(crate) fn mpv_path(path: &Path) -> Result<CString> {
    if !path.is_absolute() && !is_stream(path) {
        return Err(Error::RelativePath(path.to_owned()));
    }
    #[cfg(unix)]
    let bytes = Some(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()));
    #[cfg(not(unix))]
    let bytes = path.to_str().map(str::as_bytes);
    bytes.and_then(|bytes| CString::new(bytes).ok()).ok_or_else(|| Error::UnsupportedPath(path.to_owned()))
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // Every update leaves the data valid, so a panic elsewhere does not spoil it.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn seconds(duration: Duration) -> String {
    format!("{:.6}", duration.as_secs_f64())
}

fn to_duration(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}
