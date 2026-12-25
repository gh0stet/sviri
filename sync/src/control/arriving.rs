//! Songs of a phone that the computer plays while they arrive.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use crate::state::random_text;

/// How long the player waits for the next piece.
const PATIENCE: Duration = Duration::from_secs(20);
/// Then the phone is asked again.
const STALLED_AFTER: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(250);
/// Songs that stay after they were played, so that going back does not load them again.
const KEPT: usize = 8;

/// Asks the phone for a song from an offset on, after [`Arrivals::expect`]. Does nothing while the
/// phone is not connected.
pub type Ask = Arc<dyn Fn(u64) + Send + Sync>;

struct Arrival {
    file: PathBuf,
    ask: Ask,
    state: Mutex<State>,
    /// Something arrived, failed, or was cancelled.
    changed: Condvar,
}

struct State {
    out: File,
    size: Option<u64>,
    /// Sorted, with gaps in between.
    have: Vec<(u64, u64)>,
    /// Where the player reads.
    reading_at: u64,
    request: Option<u64>,
    heard_at: Instant,
    /// The phone cannot supply it.
    failed: bool,
}

impl State {
    /// End of what is there from `at` on without a gap.
    fn there_until(&self, at: u64) -> u64 {
        self.have.iter().find(|(start, end)| (*start..*end).contains(&at)).map_or(at, |(_, end)| *end)
    }

    fn add(&mut self, start: u64, end: u64) {
        self.have.push((start, end));
        self.have.sort_unstable();
        self.have = self.have.drain(..).fold(Vec::new(), |mut all, (start, end)| {
            match all.last_mut() {
                Some((_, last)) if start <= *last => *last = end.max(*last),
                _ => all.push((start, end)),
            }
            all
        });
    }

    /// The first missing byte after where the player reads, or else the first of all.
    fn missing(&self) -> Option<u64> {
        let size = self.size?;
        [self.reading_at, 0].into_iter().map(|at| self.there_until(at)).find(|at| *at < size)
    }

    fn is_complete(&self) -> bool {
        self.size.is_some() && self.missing().is_none()
    }
}

impl Arrival {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Makes sure that the phone is sending. Returns the state again, because asking must not
    /// happen under the lock.
    fn keep_going<'a>(&'a self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        let stalled = state.request.is_none() || state.heard_at.elapsed() > STALLED_AFTER;
        if state.failed || state.is_complete() || !stalled {
            return state;
        }
        let from = state.missing().unwrap_or(0);
        drop(state);
        (self.ask)(from);
        self.lock()
    }

    /// Waits until `ready` has an answer.
    fn wait<T>(&self, cancelled: &AtomicBool, ready: impl Fn(&mut State) -> Option<T>) -> io::Result<T> {
        let started = Instant::now();
        let mut state = self.lock();
        loop {
            if let Some(answer) = ready(&mut state) {
                return Ok(answer);
            }
            if cancelled.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if state.failed {
                return Err(io::ErrorKind::NotFound.into());
            }
            if started.elapsed() > PATIENCE {
                return Err(io::ErrorKind::TimedOut.into());
            }
            state = self.keep_going(state);
            state = self.changed.wait_timeout(state, LOOK_AGAIN).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

impl Drop for Arrival {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// A song of a phone, readable while it arrives. Reading waits for what is not there yet.
pub struct ArrivingSong {
    arrival: Arc<Arrival>,
    file: File,
    position: u64,
    size: u64,
    cancelled: Arc<AtomicBool>,
}

impl ArrivingSong {
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Ends a `read` that waits, from any thread, and all later ones.
    pub fn canceller(&self) -> Box<dyn Fn() + Send + Sync> {
        let (arrival, cancelled) = (Arc::downgrade(&self.arrival), self.cancelled.clone());
        Box::new(move || {
            cancelled.store(true, Ordering::Relaxed);
            if let Some(arrival) = arrival.upgrade() {
                arrival.changed.notify_all();
            }
        })
    }
}

impl Read for ArrivingSong {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let position = self.position;
        if position >= self.size || buffer.is_empty() {
            return Ok(0);
        }
        let end = self.arrival.wait(&self.cancelled, |state| {
            state.reading_at = position;
            Some(state.there_until(position)).filter(|end| *end > position)
        })?;
        let count = buffer.len().min((end - position) as usize);
        self.file.seek(SeekFrom::Start(position))?;
        let read = self.file.read(&mut buffer[..count])?;
        self.position += read as u64;
        Ok(read)
    }
}

impl Seek for ArrivingSong {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let position = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.size.checked_add_signed(by),
            SeekFrom::Current(by) => self.position.checked_add_signed(by),
        };
        self.position = position.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

/// All songs that are arriving or have arrived.
pub struct Arrivals {
    dir: PathBuf,
    /// The last one used comes last.
    songs: Mutex<Vec<(String, Arc<Arrival>)>>,
    requests: Mutex<HashMap<u64, Weak<Arrival>>>,
}

impl Arrivals {
    /// Deletes what an earlier run left in `dir`.
    pub fn new(dir: &Path) -> io::Result<Self> {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir)?;
        Ok(Self { dir: dir.to_owned(), songs: Mutex::default(), requests: Mutex::default() })
    }

    /// Opens the song that `key` stands for. Waits until the phone has said how long it is.
    pub fn open(&self, key: &str, ask: Ask) -> io::Result<ArrivingSong> {
        let arrival = self.arrival(key, ask)?;
        let cancelled = Arc::new(AtomicBool::new(false));
        // A song that failed before gets another chance.
        arrival.lock().failed = false;
        let size = arrival.wait(&cancelled, |state| state.size)?;
        Ok(ArrivingSong { file: File::open(&arrival.file)?, arrival, position: 0, size, cancelled })
    }

    fn arrival(&self, key: &str, ask: Ask) -> io::Result<Arc<Arrival>> {
        let mut songs = self.songs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(index) = songs.iter().position(|(other, _)| other == key) {
            let known = songs.remove(index);
            songs.push(known.clone());
            return Ok(known.1);
        }
        let file = self.dir.join(random_text::<12>());
        let state = State {
            out: File::create(&file)?,
            size: None,
            have: Vec::new(),
            reading_at: 0,
            request: None,
            heard_at: Instant::now(),
            failed: false,
        };
        let arrival = Arc::new(Arrival { file, ask, state: Mutex::new(state), changed: Condvar::new() });
        songs.push((key.to_owned(), arrival.clone()));
        while songs.len() > KEPT
            && let Some(unused) = songs.iter().position(|(_, song)| Arc::strong_count(song) == 1)
        {
            songs.remove(unused);
        }
        Ok(arrival)
    }

    /// Call this with a request before it is sent. `key` is what it is for.
    pub fn expect(&self, request: u64, key: &str) {
        let songs = self.songs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, arrival)) = songs.iter().find(|(other, _)| other == key) {
            let mut requests = self.requests.lock().unwrap_or_else(|e| e.into_inner());
            requests.retain(|_, arrival| arrival.strong_count() > 0);
            requests.insert(request, Arc::downgrade(arrival));
            let mut state = arrival.lock();
            (state.request, state.heard_at) = (Some(request), Instant::now());
        }
    }

    fn find(&self, request: u64) -> Option<Arc<Arrival>> {
        self.requests.lock().unwrap_or_else(|e| e.into_inner()).get(&request)?.upgrade()
    }

    /// Takes a piece of a song. Returns where the phone should go on, or `None` if it should stop.
    pub fn part(&self, request: u64, offset: u64, size: u64, bytes: &[u8]) -> io::Result<Option<u64>> {
        let Some(arrival) = self.find(request) else { return Ok(None) };
        let mut state = arrival.lock();
        // Replaced by a newer request.
        if state.request.is_some_and(|current| current != request) {
            return Ok(None);
        }
        let end = offset + bytes.len() as u64;
        // The file changed on the phone while it was read, or this makes no sense at all.
        if state.size.is_some_and(|known| known != size) || end > size || (bytes.is_empty() && size > 0) {
            state.failed = true;
            arrival.changed.notify_all();
            return Ok(None);
        }
        state.out.seek(SeekFrom::Start(offset))?;
        state.out.write_all(bytes)?;
        state.size = Some(size);
        state.add(offset, end);
        state.request = Some(request);
        state.heard_at = Instant::now();
        arrival.changed.notify_all();
        Ok(state.missing())
    }

    /// The phone does not have the song.
    pub fn failed(&self, request: u64) {
        if let Some(arrival) = self.find(request) {
            arrival.lock().failed = true;
            arrival.changed.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_is_there_and_asks_for_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let arrivals = Arc::new(Arrivals::new(&dir.path().join("songs")).unwrap());
        let song: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();

        // A phone that sends pieces of 7 KB from wherever it is asked to.
        let (phone, data) = (Arc::downgrade(&arrivals), song.clone());
        let offsets = Arc::new(Mutex::new(Vec::new()));
        let asked = offsets.clone();
        let ask: Ask = Arc::new(move |from| {
            let (phone, data, asked) = (phone.clone(), data.clone(), asked.clone());
            phone.upgrade().unwrap().expect(1, "a");
            std::thread::spawn(move || {
                let mut next = Some(from);
                while let Some(at) = next {
                    asked.lock().unwrap().push(at);
                    std::thread::sleep(Duration::from_millis(3));
                    let end = (at as usize + 7000).min(data.len());
                    let Some(phone) = phone.upgrade() else { return };
                    next = phone.part(1, at, data.len() as u64, &data[at as usize..end]).unwrap();
                }
            });
        });

        let mut reader = arrivals.open("a", ask.clone()).unwrap();
        assert_eq!(reader.size(), 100_000);
        // Players look at the end first. That must not wait for all that is in between.
        reader.seek(SeekFrom::End(-10)).unwrap();
        let mut end = Vec::new();
        reader.read_to_end(&mut end).unwrap();
        assert_eq!(end, song[song.len() - 10..]);
        reader.seek(SeekFrom::Start(0)).unwrap();
        let mut all = Vec::new();
        reader.read_to_end(&mut all).unwrap();
        assert_eq!(all, song);
        let mut offsets = offsets.lock().unwrap().clone();
        let count = offsets.len();
        assert!(count < 20, "{offsets:?}");
        offsets.dedup();
        assert_eq!(offsets.len(), count);

        // The second time nothing is asked for.
        let never: Ask = Arc::new(|_| panic!("it is all there"));
        let mut again = Vec::new();
        arrivals.open("a", never).unwrap().read_to_end(&mut again).unwrap();
        assert_eq!(again, song);
    }

    #[test]
    fn a_waiting_reader_can_be_cancelled_or_told_that_there_is_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let arrivals = Arrivals::new(&dir.path().join("songs")).unwrap();
        let reader = std::thread::scope(|scope| {
            let opening = scope.spawn(|| arrivals.open("a", Arc::new(|_| {})));
            std::thread::sleep(Duration::from_millis(50));
            arrivals.expect(5, "a");
            assert_eq!(arrivals.part(5, 0, 100, &[1; 40]).unwrap(), Some(40));
            opening.join().unwrap()
        });
        let mut reader = reader.unwrap();
        let mut buffer = [0; 64];
        assert_eq!(reader.read(&mut buffer).unwrap(), 40);
        let cancel = reader.canceller();
        let waiting = std::thread::spawn(move || reader.read(&mut buffer).map_err(|e| e.kind()));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!waiting.is_finished());
        cancel();
        assert_eq!(waiting.join().unwrap(), Err(io::ErrorKind::Interrupted));

        std::thread::scope(|scope| {
            let opening = scope.spawn(|| arrivals.open("b", Arc::new(|_| {})).map(drop));
            std::thread::sleep(Duration::from_millis(50));
            arrivals.expect(6, "b");
            arrivals.failed(6);
            assert_eq!(opening.join().unwrap().unwrap_err().kind(), io::ErrorKind::NotFound);
        });
    }

    #[test]
    fn unused_songs_are_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let arrivals = Arrivals::new(dir.path()).unwrap();
        for i in 0..20 {
            arrivals.arrival(&i.to_string(), Arc::new(|_| {})).unwrap();
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), KEPT);
    }
}
