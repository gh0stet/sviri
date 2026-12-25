//! Decides on the phone when to sync and download, and tells the UI how it is going.
//!
//! Works on two threads of its own, so that a long download does not hold up a sync. It needs
//! nothing from the UI while it works, which matters when the screen is off.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use music_core::{Library, Lyrics, OfflineSummary};

use crate::{Client, DownloadProgress, Error, Result};

/// How often a running download is reported.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(500);
/// Waiting time after a download lost the desktop. The last one repeats.
const RETRY_AFTER: [Duration; 4] =
    [Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30)];
/// Then the phone may sleep again. The next sync continues the downloads.
const GIVE_UP_AFTER: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Activity {
    #[default]
    Idle,
    Syncing,
    /// Looking for songs that are on both devices.
    Comparing {
        done: usize,
        total: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The desktop is off, asleep, not sharing, or on another network.
    Unreachable,
    /// The desktop has removed this phone.
    NotPaired,
    Other(String),
}

impl From<Error> for Problem {
    fn from(e: Error) -> Self {
        match e {
            Error::Unreachable => Self::Unreachable,
            Error::NotPaired => Self::NotPaired,
            e => Self::Other(e.to_string()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhoneStatus {
    /// Name of the paired desktop.
    pub desktop: Option<String>,
    pub activity: Activity,
    /// Unix time in milliseconds of the last sync that worked.
    pub synced_at: Option<u64>,
    /// Why the last sync did not work.
    pub sync_problem: Option<Problem>,
    /// Set while downloads run, also while they wait for the desktop to come back.
    pub download: Option<DownloadProgress>,
    /// Why downloads stopped, or why they are waiting.
    pub download_problem: Option<Problem>,
    pub offline: OfflineSummary,
    /// Goes up when lists have to be read again.
    pub list_version: u64,
    /// Goes up when lists are the same, but the state of some tracks is not.
    pub track_version: u64,
}

#[derive(Default)]
struct Work {
    sync: bool,
    download: bool,
    stop: bool,
}

type Listener = Box<dyn Fn(PhoneStatus) + Send>;

struct Shared {
    library: Arc<Library>,
    dir: PathBuf,
    downloads: PathBuf,
    client: Mutex<Option<Arc<Client>>>,
    status: Mutex<PhoneStatus>,
    listener: Mutex<Option<Listener>>,
    work: Mutex<Work>,
    wake: Condvar,
    cancel_download: AtomicBool,
    cancel_compare: AtomicBool,
}

/// Keeps this phone in step with its desktop. Works until dropped.
pub struct Phone {
    shared: Arc<Shared>,
    /// Pairing and unpairing do not overlap.
    pairing: Mutex<()>,
    threads: Vec<JoinHandle<()>>,
}

impl Phone {
    /// `dir` keeps the pairing, `downloads` the offline music. Does nothing until told to.
    pub fn open(library: Arc<Library>, dir: &Path, downloads: &Path) -> Result<Self> {
        let client = Client::open(library.clone(), dir, downloads)?.map(Arc::new);
        let status = PhoneStatus {
            desktop: client.as_ref().map(|c| c.server_name()),
            synced_at: std::fs::read_to_string(dir.join(SYNCED_AT)).ok().and_then(|t| t.parse().ok()),
            ..PhoneStatus::default()
        };
        let shared = Arc::new(Shared {
            library,
            dir: dir.to_owned(),
            downloads: downloads.to_owned(),
            client: Mutex::new(client),
            status: Mutex::new(status),
            listener: Mutex::new(None),
            work: Mutex::default(),
            wake: Condvar::new(),
            cancel_download: AtomicBool::new(false),
            cancel_compare: AtomicBool::new(false),
        });
        let start = |name: &str, run: fn(&Shared)| {
            let shared = shared.clone();
            std::thread::Builder::new().name(name.into()).spawn(move || run(&shared))
        };
        let threads = vec![start("sync", Shared::sync_loop)?, start("download", Shared::download_loop)?];
        Ok(Self { shared, pairing: Mutex::new(()), threads })
    }

    /// Sends the status now and after every change, from background threads. Replaces an earlier
    /// listener.
    pub fn listen(&self, listener: impl Fn(PhoneStatus) + Send + 'static) {
        *lock(&self.shared.listener) = Some(Box::new(listener));
        self.shared.report();
    }

    pub fn status(&self) -> PhoneStatus {
        self.shared.status()
    }

    /// Pairs with the desktop whose QR code says `code`, and starts the first sync. Replaces an
    /// earlier pairing, but only if this one works.
    pub fn pair(&self, code: &str, device_name: &str) -> Result<()> {
        let _guard = lock(&self.pairing);
        let shared = &self.shared;
        let client = Client::pair(shared.library.clone(), &shared.dir, &shared.downloads, code, device_name)?;
        let name = client.server_name();
        if let Some(old) = lock(&shared.client).replace(Arc::new(client)) {
            old.close();
        }
        shared.change(|status| {
            status.desktop = Some(name);
            status.sync_problem = None;
            status.download_problem = None;
        });
        self.sync();
        Ok(())
    }

    /// Ends the pairing. Downloaded music stays, everything else from the desktop disappears.
    pub fn unpair(&self) -> Result<()> {
        let _guard = lock(&self.pairing);
        let shared = &self.shared;
        let Some(client) = lock(&shared.client).take() else { return Ok(()) };
        let result = client.unpair();
        let _ = std::fs::remove_file(shared.dir.join(SYNCED_AT));
        shared.change(|status| {
            *status = PhoneStatus {
                list_version: status.list_version + 1,
                track_version: status.track_version,
                ..PhoneStatus::default()
            }
        });
        result
    }

    /// Syncs soon, then continues with downloads that are waiting.
    pub fn sync(&self) {
        self.shared.cancel_compare.store(true, Ordering::Relaxed);
        lock(&self.shared.work).sync = true;
        self.shared.wake.notify_all();
    }

    /// Downloads tracks, or removes their copies from this phone.
    pub fn set_offline(&self, tracks: &[i64], offline: bool) -> Result<()> {
        self.shared.library.set_offline(tracks, offline)?;
        self.shared.change(|status| {
            // A queue may hold the path of a file that is gone now.
            status.list_version += u64::from(!offline);
            status.track_version += 1;
        });
        self.restart_downloads();
        Ok(())
    }

    pub fn download_all(&self) -> Result<()> {
        self.set_offline(&self.shared.library.tracks_not_downloaded()?, true)
    }

    /// Forgets the downloads that are not finished. Finished ones stay.
    pub fn cancel_downloads(&self) -> Result<()> {
        let pending = self.shared.library.pending_downloads()?;
        // One with an older copy is only waiting for an update. That copy must not be deleted.
        let ids: Vec<i64> = pending.iter().filter(|t| t.file.is_none()).map(|t| t.id).collect();
        self.shared.library.set_offline(&ids, false)?;
        self.pause_downloads();
        self.shared.change(|status| {
            status.track_version += 1;
            status.download_problem = None;
        });
        Ok(())
    }

    /// Stops downloading until the next sync.
    pub fn pause_downloads(&self) {
        let mut work = lock(&self.shared.work);
        work.download = false;
        self.shared.cancel_download.store(true, Ordering::Relaxed);
        drop(work);
        self.shared.wake.notify_all();
    }

    fn restart_downloads(&self) {
        let mut work = lock(&self.shared.work);
        work.download = true;
        self.shared.cancel_download.store(true, Ordering::Relaxed);
        drop(work);
        self.shared.wake.notify_all();
    }

    /// Progress of the running downloads. Cheap enough to ask for every second.
    pub fn download(&self) -> Option<DownloadProgress> {
        lock(&self.shared.status).download
    }

    /// Whether downloads are waiting for the desktop to come back.
    pub fn is_waiting(&self) -> bool {
        let status = lock(&self.shared.status);
        status.download.is_some() && status.download_problem.is_some()
    }

    /// Whether this is the library that it syncs.
    pub fn uses(&self, library: &Arc<Library>) -> bool {
        Arc::ptr_eq(&self.shared.library, library)
    }

    /// What to give the player for `track`. See [`Client::playback_source`].
    pub fn playback_source(&self, track: i64) -> Result<String> {
        let client = self.shared.client().ok_or(Error::NotPaired)?;
        client.playback_source(track)
    }

    /// Lyrics of `track`. See [`Client::lyrics`].
    pub fn lyrics(&self, track: i64) -> Result<Option<Lyrics>> {
        match self.shared.client() {
            Some(client) => client.lyrics(track),
            None => Ok(self.shared.library.lyrics(track)?),
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        lock(&self.shared.work).stop = true;
        self.shared.cancel_download.store(true, Ordering::Relaxed);
        self.shared.cancel_compare.store(true, Ordering::Relaxed);
        if let Some(client) = self.shared.client() {
            client.close();
        }
        self.shared.wake.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// File with the time of the last sync.
const SYNCED_AT: &str = "synced-at";

impl Shared {
    fn client(&self) -> Option<Arc<Client>> {
        lock(&self.client).clone()
    }

    fn status(&self) -> PhoneStatus {
        // Without the lock on the status, because the database can take a moment.
        let offline = self.library.offline_summary().unwrap_or_default();
        PhoneStatus { offline, ..lock(&self.status).clone() }
    }

    fn report(&self) {
        // The status is read under the lock, so that an older one never arrives last.
        let listener = lock(&self.listener);
        if let Some(listener) = &*listener {
            listener(self.status());
        }
    }

    fn change(&self, change: impl FnOnce(&mut PhoneStatus)) {
        change(&mut lock(&self.status));
        self.report();
    }

    /// Like [`Shared::change`], but not if `client` was replaced or unpaired in the meantime.
    fn change_for(&self, client: &Arc<Client>, change: impl FnOnce(&mut PhoneStatus)) {
        let current = lock(&self.client);
        if !current.as_ref().is_some_and(|c| Arc::ptr_eq(c, client)) {
            return;
        }
        change(&mut lock(&self.status));
        drop(current);
        self.report();
    }

    fn sync_loop(&self) {
        loop {
            {
                let mut work = lock(&self.work);
                while !work.sync && !work.stop {
                    work = self.wake.wait(work).unwrap_or_else(|e| e.into_inner());
                }
                if work.stop {
                    return;
                }
                work.sync = false;
                self.cancel_compare.store(false, Ordering::Relaxed);
            }
            if let Some(client) = self.client() {
                self.sync_once(&client);
            }
        }
    }

    fn sync_once(&self, client: &Arc<Client>) {
        self.change_for(client, |status| status.activity = Activity::Syncing);
        let result = client.sync_with(&|report| {
            self.change_for(client, |status| {
                status.list_version += u64::from(report.changed + report.removed > 0);
            });
            if report.to_download > 0 {
                lock(&self.work).download = true;
                self.wake.notify_all();
            }
        });
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let worked = result.is_ok();
        if worked {
            // Only costs the user a correct time after a restart.
            let _ = std::fs::write(self.dir.join(SYNCED_AT), now.to_string());
        }
        self.change_for(client, |status| {
            status.activity = Activity::Idle;
            match result {
                Ok(report) => {
                    status.synced_at = Some(now);
                    status.sync_problem = None;
                    // Now with covers.
                    status.track_version += u64::from(report.changed > 0);
                }
                Err(Error::Cancelled) => {}
                Err(e) => status.sync_problem = Some(e.into()),
            }
        });
        if worked {
            self.compare(client);
        }
    }

    fn compare(&self, client: &Arc<Client>) {
        let reported = Mutex::new(None::<Instant>);
        let merged = client.merge_own_files(&self.cancel_compare, &|done, total| {
            let mut reported = lock(&reported);
            if done < total && reported.is_none_or(|at| at.elapsed() > PROGRESS_INTERVAL) {
                *reported = Some(Instant::now());
                self.change_for(client, |status| status.activity = Activity::Comparing { done, total });
            }
        });
        self.change_for(client, |status| {
            status.activity = Activity::Idle;
            // A failure is not worth a message: the songs show up twice until the next sync.
            // Some can have been merged before it.
            status.list_version += u64::from(!matches!(merged, Ok(0)));
        });
    }

    fn download_loop(&self) {
        loop {
            {
                let mut work = lock(&self.work);
                while !work.download && !work.stop {
                    work = self.wake.wait(work).unwrap_or_else(|e| e.into_inner());
                }
                if work.stop {
                    return;
                }
                work.download = false;
                self.cancel_download.store(false, Ordering::Relaxed);
            }
            if let Some(client) = self.client() {
                self.download(&client);
            }
        }
    }

    fn download(&self, client: &Arc<Client>) {
        let mut retries = 0;
        let mut last_progress = Instant::now();
        loop {
            let seen = Mutex::new((Instant::now(), DownloadProgress::default()));
            let result = client.download_pending(&self.cancel_download, &|progress| {
                let (at, last) = &mut *lock(&seen);
                if progress.tracks_done < progress.tracks_total
                    && (last.tracks_total == 0 || at.elapsed() > PROGRESS_INTERVAL)
                {
                    let finished = progress.tracks_done > last.tracks_done;
                    (*at, *last) = (Instant::now(), progress);
                    self.change_for(client, |status| {
                        status.download = Some(progress);
                        status.track_version += u64::from(finished);
                        if progress.bytes_done > 0 {
                            status.download_problem = None;
                        }
                    });
                }
            });
            if lock(&seen).1.bytes_done > 0 {
                (retries, last_progress) = (0, Instant::now());
            }
            let problem = match result {
                Ok(report) => match report.failed.first() {
                    Some((_, reason)) if !report.cancelled => {
                        Some(Problem::Other(format!("{} not downloaded: {reason}", report.failed.len())))
                    }
                    _ => None,
                },
                Err(Error::Unreachable) if last_progress.elapsed() < GIVE_UP_AFTER => {
                    self.change_for(client, |status| {
                        status.download_problem = Some(Problem::Unreachable);
                        status.track_version += 1;
                    });
                    if self.wait_for_retry(RETRY_AFTER[retries.min(RETRY_AFTER.len() - 1)]) {
                        retries += 1;
                        continue;
                    }
                    None
                }
                Err(Error::Cancelled) => None,
                Err(e) => Some(e.into()),
            };
            client.delete_partial_downloads();
            self.change_for(client, |status| {
                status.download = None;
                status.download_problem = problem;
                status.track_version += 1;
            });
            return;
        }
    }

    /// Returns false if the downloads were stopped meanwhile. A sync that worked ends the wait.
    fn wait_for_retry(&self, duration: Duration) -> bool {
        let until = Instant::now() + duration;
        let mut work = lock(&self.work);
        loop {
            if self.cancel_download.load(Ordering::Relaxed) || work.stop {
                return false;
            }
            let left = until.saturating_duration_since(Instant::now());
            if work.download || left.is_zero() {
                work.download = false;
                return true;
            }
            work = self.wake.wait_timeout(work, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
