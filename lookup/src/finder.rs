use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use music_core::{Library, Wanted};

use crate::{Error, Result, Services, Song, Web};

/// How long the whole library waits after a service could not be reached.
const RETRY: Duration = Duration::from_secs(120);

/// How often to look whether the library has new songs.
const NEW_SONGS: Duration = Duration::from_secs(600);

/// Between two songs of the whole library. Those that miss nothing cost no request, but reading them
/// one after the other would keep an old disk busy.
const BREATH: Duration = Duration::from_millis(50);

/// So many strange answers in a row mean that a service has changed, and not that a song is odd.
const STRANGE: u32 = 5;

/// Why the search has stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Offline(String),
    Busy(String),
    Other(String),
}

/// How far the search for the songs that the user has chosen has come.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: u32,
    pub total: u32,
    /// How many of `done` something was found for.
    pub found: u32,
    pub trouble: Option<Trouble>,
}

/// Looks songs up in the background, one at a time.
pub struct Finder {
    shared: Arc<Shared>,
}

struct Shared {
    library: Arc<Library>,
    services: Services,
    on_change: Box<dyn Fn(Progress) + Send + Sync>,
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    /// The user's choice, which goes first.
    chosen: VecDeque<(i64, Wanted)>,
    progress: Progress,
    /// Set while the whole library is to be looked through.
    everything: Option<Wanted>,
    /// The id of the last song of the library that was looked up.
    after: i64,
    /// The whole library rests until then.
    rest: Option<Instant>,
    strange: u32,
    closed: bool,
}

struct Job {
    track: i64,
    wanted: Wanted,
    chosen: bool,
}

impl Finder {
    /// Does nothing until it is told what to look for. `on_change` is called after each song, from
    /// another thread.
    pub fn new(
        library: Arc<Library>,
        web: Box<dyn Web>,
        on_change: impl Fn(Progress) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            library,
            services: Services::new(web),
            on_change: Box::new(on_change),
            state: Mutex::default(),
            wake: Condvar::new(),
        });
        let worker = shared.clone();
        thread::Builder::new().name("song-info".into()).spawn(move || worker.run())?;
        Ok(Self { shared })
    }

    /// Looks these songs up now, also if that was done before.
    pub fn look_up(&self, tracks: &[i64], wanted: Wanted) {
        let mut state = self.shared.state();
        if state.chosen.is_empty() {
            state.progress = Progress::default();
        }
        state.progress.total += tracks.len() as u32;
        state.progress.trouble = None;
        state.chosen.extend(tracks.iter().map(|id| (*id, wanted)));
        drop(state);
        self.shared.changed();
    }

    /// Forgets the songs that [`Finder::look_up`] has not come to yet.
    pub fn stop(&self) {
        let mut state = self.shared.state();
        state.chosen.clear();
        state.progress.total = state.progress.done;
        drop(state);
        self.shared.changed();
    }

    /// Looks through the whole library, a song at a time, whenever there is nothing else to do.
    /// `None` stops that.
    pub fn look_through_library(&self, wanted: Option<Wanted>) {
        let mut state = self.shared.state();
        state.everything = wanted;
        state.after = 0;
        state.rest = None;
        drop(state);
        self.shared.changed();
    }

    pub fn progress(&self) -> Progress {
        self.shared.state().progress.clone()
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.shared.state().closed = true;
        self.shared.wake.notify_all();
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        self.wake.notify_all();
        (self.on_change)(self.state().progress.clone());
    }

    fn run(&self) {
        let _ = self.library.drop_unused_covers();
        while let Some(job) = self.next() {
            let result = self.work(&job);
            self.finish(&job, result);
            if !job.chosen {
                thread::sleep(BREATH);
            }
        }
    }

    /// Waits for something to do. `None` when the finder is gone.
    fn next(&self) -> Option<Job> {
        let mut state = self.state();
        loop {
            if state.closed {
                return None;
            }
            if let Some((track, wanted)) = state.chosen.pop_front() {
                return Some(Job { track, wanted, chosen: true });
            }
            let now = Instant::now();
            let rest = state.rest.map(|until| until.saturating_duration_since(now)).unwrap_or_default();
            let mut wait = Duration::MAX;
            if let Some(wanted) = state.everything {
                wait = rest;
                if rest.is_zero() {
                    if let Ok(Some(track)) = self.library.next_to_look_up(wanted, state.after) {
                        return Some(Job { track, wanted, chosen: false });
                    }
                    // Through. Starts over later, for what is new by then.
                    let _ = self.library.drop_unused_covers();
                    state.after = 0;
                    state.rest = Some(now + NEW_SONGS);
                    wait = NEW_SONGS;
                }
            }
            state = if wait == Duration::MAX {
                self.wake.wait(state).unwrap_or_else(PoisonError::into_inner)
            } else {
                self.wake.wait_timeout(state, wait).unwrap_or_else(PoisonError::into_inner).0
            };
        }
    }

    /// Returns whether anything was found.
    fn work(&self, job: &Job) -> Result<bool> {
        let lookup = match self.library.missing_info(job.track, job.wanted) {
            Ok(Some(lookup)) => lookup,
            // It has everything, or it cannot be read, and so it could not be changed either.
            Ok(None) | Err(_) => {
                self.library.save_lookup(job.track, job.wanted, None)?;
                return Ok(false);
            }
        };
        let song = Song {
            file_name: lookup.file_name(),
            title: lookup.tags.title,
            artist: lookup.tags.artist,
            album: lookup.tags.album,
            folders: lookup.folders,
            duration: Duration::from_millis(lookup.track.duration_ms.max(0) as u64),
        };
        let found = self.services.look_up(&song, &lookup.missing)?;
        let any = found.is_some();
        self.library.save_lookup(job.track, job.wanted, found.map(|f| (f.fill, f.cover)))?;
        Ok(any)
    }

    fn finish(&self, job: &Job, result: Result<bool>) {
        let mut state = self.state();
        let trouble = match result {
            Ok(found) => {
                state.strange = 0;
                state.progress.found += u32::from(found && job.chosen);
                None
            }
            Err(Error::Offline(host)) => Some(Trouble::Offline(host)),
            Err(Error::Busy(host)) => Some(Trouble::Busy(host)),
            Err(error) => {
                state.strange += 1;
                (state.strange >= STRANGE).then(|| Trouble::Other(error.to_string()))
            }
        };
        if trouble.is_none() {
            if job.chosen {
                // After a stop, the song that was still on its way does not count.
                state.progress.done = (state.progress.done + 1).min(state.progress.total);
            } else {
                state.after = job.track;
                state.progress.trouble = None;
            }
        } else {
            state.strange = 0;
            state.rest = Some(Instant::now() + RETRY);
            state.chosen.clear();
            state.progress.total = state.progress.done;
            state.progress.trouble = trouble;
        }
        drop(state);
        (self.on_change)(self.state().progress.clone());
    }
}
