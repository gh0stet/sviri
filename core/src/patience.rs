//! File access with a time limit. Nothing can end a read that hangs, as they do on a dying USB
//! stick, so the work runs on other threads and is left behind when it takes too long.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How often a waiting scan looks at whether it was cancelled.
pub const TICK: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    /// With the time it took.
    Done(T, Duration),
    /// The work panicked.
    Crashed,
    TooSlow,
    /// Cancelled before it was done.
    Skipped,
}

type Work<J, T> = dyn Fn(&J) -> T + Send + Sync;

struct Shared<J, T> {
    jobs: Vec<J>,
    work: Box<Work<J, T>>,
    next: AtomicUsize,
    stop: AtomicBool,
    /// When each job was started that is not done yet and not given up.
    running: Mutex<HashMap<usize, Instant>>,
}

/// Does all jobs on up to `threads` threads. The results are in the order of the jobs, which come
/// back too, unless a thread was left behind with them. Calls `on_wait` with the number of finished
/// jobs after each one and at least every [`TICK`]. When it returns false, the rest is skipped.
pub fn work_through<J: Send + Sync + 'static, T: Send + 'static>(
    jobs: Vec<J>,
    threads: usize,
    limit: Duration,
    work: impl Fn(&J) -> T + Send + Sync + 'static,
    on_wait: &mut dyn FnMut(usize) -> bool,
) -> std::io::Result<Vec<Outcome<T>>> {
    let count = jobs.len();
    let shared = Arc::new(Shared {
        jobs,
        work: Box::new(work),
        next: AtomicUsize::new(0),
        stop: AtomicBool::new(false),
        running: Mutex::new(HashMap::new()),
    });
    let (sender, results) = channel();
    for _ in 0..threads.clamp(1, count.max(1)) {
        start(&shared, &sender)?;
    }
    let mut outcomes: Vec<_> = (0..count).map(|_| Outcome::Skipped).collect();
    let mut left = count;
    while left > 0 {
        if !on_wait(count - left) {
            shared.stop.store(true, Ordering::Relaxed);
            break;
        }
        if let Ok((job, outcome)) = results.recv_timeout(TICK) {
            outcomes[job] = outcome;
            left -= 1;
        }
        let late: Vec<usize> = lock(&shared.running)
            .extract_if(|_, started| started.elapsed() > limit)
            .map(|(job, _)| job)
            .collect();
        for job in late {
            outcomes[job] = Outcome::TooSlow;
            left -= 1;
            // Its thread may never come back.
            start(&shared, &sender)?;
        }
    }
    on_wait(count - left);
    Ok(outcomes)
}

fn start<J: Send + Sync + 'static, T: Send + 'static>(
    shared: &Arc<Shared<J, T>>,
    results: &Sender<(usize, Outcome<T>)>,
) -> std::io::Result<()> {
    let (shared, results) = (shared.clone(), results.clone());
    std::thread::Builder::new().name("scan-read".into()).spawn(move || {
        while !shared.stop.load(Ordering::Relaxed) {
            let job = shared.next.fetch_add(1, Ordering::Relaxed);
            let Some(input) = shared.jobs.get(job) else { return };
            let started = Instant::now();
            lock(&shared.running).insert(job, started);
            let result = catch_unwind(AssertUnwindSafe(|| (shared.work)(input)));
            // Given up, and another thread has taken over.
            if lock(&shared.running).remove(&job).is_none() {
                return;
            }
            let outcome = result.map_or(Outcome::Crashed, |result| Outcome::Done(result, started.elapsed()));
            if results.send((job, outcome)).is_err() {
                return;
            }
        }
    })?;
    Ok(())
}

/// Questions about folders that were asked and not answered yet, so that a dead drive does not
/// collect more and more waiting threads.
#[derive(Clone, Default)]
pub struct Unanswered(Arc<Mutex<HashMap<String, Instant>>>);

impl Unanswered {
    /// Starts `question` on its own thread. `None` if an earlier one about the same `subject` has
    /// been waiting for longer than `limit`.
    pub fn ask<T: Send + 'static>(
        &self,
        subject: &str,
        limit: Duration,
        question: impl FnOnce() -> T + Send + 'static,
    ) -> Option<Receiver<T>> {
        loop {
            let mut waiting = lock(&self.0);
            match waiting.get(subject) {
                None => {
                    waiting.insert(subject.to_owned(), Instant::now());
                    break;
                }
                Some(since) if since.elapsed() > limit => return None,
                Some(_) => {}
            }
            drop(waiting);
            std::thread::sleep(TICK / 4);
        }
        let (answer, receiver) = channel();
        let done = Done(self.clone(), subject.to_owned());
        let thread = std::thread::Builder::new().name("scan-folder".into()).spawn(move || {
            // Before the answer, so that the next question does not wait for this one.
            let result = question();
            drop(done);
            let _ = answer.send(result);
        });
        thread.is_ok().then_some(receiver)
    }

    /// Asks and waits for the answer.
    pub fn answer<T: Send + 'static>(
        &self,
        subject: &str,
        limit: Duration,
        question: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        self.ask(subject, limit, question)?.recv_timeout(limit).ok()
    }
}

/// Also takes the subject off the list if the question panics.
struct Done(Unanswered, String);

impl Drop for Done {
    fn drop(&mut self) {
        lock(&self.0.0).remove(&self.1);
    }
}

/// Waits for an answer as long as `alive` returns true, which is called every [`TICK`].
pub fn wait_for<T>(answer: &Receiver<T>, alive: &mut dyn FnMut() -> bool) -> Option<T> {
    loop {
        match answer.recv_timeout(TICK) {
            Ok(answer) => return Some(answer),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) if !alive() => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Long enough for a busy computer to do what does not hang.
    const SHORT: Duration = Duration::from_secs(2);

    #[test]
    fn a_job_that_hangs_or_panics_does_not_hold_up_the_others() {
        let started = Instant::now();
        let work = |job: &u32| match job {
            0 | 1 => std::thread::sleep(Duration::from_secs(60)),
            5 => panic!("broken file"),
            _ => {}
        };
        // Both threads get stuck at once.
        let outcomes = work_through((0..50).collect(), 2, SHORT, work, &mut |_| true).unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
        for (job, outcome) in outcomes.iter().enumerate() {
            match job {
                0 | 1 => assert_eq!(*outcome, Outcome::TooSlow),
                5 => assert_eq!(*outcome, Outcome::Crashed),
                _ => assert!(matches!(outcome, Outcome::Done(..)), "{job}"),
            }
        }
    }

    #[test]
    fn stopping_does_not_wait_for_a_job_that_hangs() {
        let started = Instant::now();
        let work = |_: &u32| std::thread::sleep(Duration::from_secs(60));
        let mut calls = 0;
        let mut on_wait = |_| {
            calls += 1;
            calls < 3
        };
        let outcomes = work_through(vec![0; 10], 2, Duration::from_secs(50), work, &mut on_wait).unwrap();
        assert!(outcomes.iter().all(|outcome| *outcome == Outcome::Skipped));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_dead_drive_is_asked_only_once() {
        let unanswered = Unanswered::default();
        let hang = || std::thread::sleep(Duration::from_secs(60));
        assert!(unanswered.answer("E:", SHORT, hang).is_none());
        std::thread::sleep(TICK);
        let started = Instant::now();
        assert!(unanswered.answer("E:", SHORT, || panic!("must not run")).is_none());
        assert!(started.elapsed() < SHORT);
        assert_eq!(unanswered.answer("C:", SHORT, || 1), Some(1));
        assert_eq!(unanswered.answer("C:", SHORT, || 2), Some(2));
    }
}
