//! Decides on the phone when to sync and download, and tells the UI how it is going.
//!
//! Works on threads of its own, so that a long download does not hold up a sync. It needs
//! nothing from the UI while it works, which matters when the screen is off.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use music_core::{Library, Lyrics, OfflineSummary};

use crate::control::Remote;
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
    /// The desktop has no folder for songs from phones, or its drive is not connected.
    NoFolder,
    DesktopFull,
    DesktopTooOld,
    Other(String),
}

impl From<Error> for Problem {
    fn from(e: Error) -> Self {
        match e {
            Error::Unreachable => Self::Unreachable,
            Error::NotPaired => Self::NotPaired,
            Error::NoFolder => Self::NoFolder,
            Error::DesktopFull => Self::DesktopFull,
            Error::DesktopTooOld => Self::DesktopTooOld,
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
    /// The same for songs that are copied to the desktop.
    pub upload: Option<DownloadProgress>,
    pub upload_problem: Option<Problem>,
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
    upload: bool,
    stop: bool,
}

/// Transfers in the two directions run at the same time, each on its own thread.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Download,
    Upload,
}

impl Work {
    fn transfer(&mut self, direction: Direction) -> &mut bool {
        match direction {
            Direction::Download => &mut self.download,
            Direction::Upload => &mut self.upload,
        }
    }
}

impl PhoneStatus {
    fn transfer(&mut self, direction: Direction) -> (&mut Option<DownloadProgress>, &mut Option<Problem>) {
        match direction {
            Direction::Download => (&mut self.download, &mut self.download_problem),
            Direction::Upload => (&mut self.upload, &mut self.upload_problem),
        }
    }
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
    cancel_upload: AtomicBool,
    cancel_compare: AtomicBool,
    remote: Arc<Remote>,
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
        let remote = Arc::new(Remote::new(library.clone(), dir));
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
            cancel_upload: AtomicBool::new(false),
            cancel_compare: AtomicBool::new(false),
            remote,
        });
        let start = |name: &str, run: fn(&Shared)| {
            let shared = shared.clone();
            std::thread::Builder::new().name(name.into()).spawn(move || run(&shared))
        };
        let threads = vec![
            start("sync", Shared::sync_loop)?,
            start("remote", Shared::remote_loop)?,
            start("download", |shared| shared.transfer_loop(Direction::Download))?,
            start("upload", |shared| shared.transfer_loop(Direction::Upload))?,
        ];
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
        shared.remote.reset();
        shared.change(|status| {
            status.desktop = Some(name);
            status.sync_problem = None;
            status.download_problem = None;
            status.upload_problem = None;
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
        shared.remote.reset();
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
        self.restart(Direction::Download);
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

    /// Copies the user's own songs to the desktop. Those that are on both devices are left out.
    pub fn upload(&self, tracks: &[i64]) -> Result<()> {
        self.shared.library.queue_uploads(tracks)?;
        self.shared.change(|status| status.track_version += 1);
        self.restart(Direction::Upload);
        Ok(())
    }

    /// Copies all songs that the desktop does not have.
    pub fn upload_all(&self) -> Result<()> {
        self.upload(&self.shared.library.tracks_only_here()?)
    }

    /// Forgets some of the songs that are not copied yet.
    pub fn remove_uploads(&self, tracks: &[i64]) -> Result<()> {
        tracks.iter().try_for_each(|track| self.shared.library.finish_upload(*track))?;
        self.shared.change(|status| status.track_version += 1);
        self.restart(Direction::Upload);
        Ok(())
    }

    /// Forgets all songs that are not copied yet.
    pub fn cancel_uploads(&self) -> Result<()> {
        self.shared.library.cancel_uploads()?;
        self.pause(Direction::Upload);
        self.shared.change(|status| {
            status.track_version += 1;
            status.upload_problem = None;
        });
        Ok(())
    }

    /// Stops downloading until the next sync.
    pub fn pause_downloads(&self) {
        self.pause(Direction::Download);
    }

    /// Stops copying songs to the desktop until the next sync.
    pub fn pause_uploads(&self) {
        self.pause(Direction::Upload);
    }

    fn pause(&self, direction: Direction) {
        self.set_work(direction, false);
    }

    fn restart(&self, direction: Direction) {
        self.set_work(direction, true);
    }

    fn set_work(&self, direction: Direction, wanted: bool) {
        let mut work = lock(&self.shared.work);
        *work.transfer(direction) = wanted;
        self.shared.cancel(direction).store(true, Ordering::Relaxed);
        drop(work);
        self.shared.wake.notify_all();
    }

    /// Progress of the running downloads. Cheap enough to ask for every second.
    pub fn download(&self) -> Option<DownloadProgress> {
        lock(&self.shared.status).download
    }

    /// The same for songs that are copied to the desktop.
    pub fn uploading(&self) -> Option<DownloadProgress> {
        lock(&self.shared.status).upload
    }

    /// Whether everything that is transferred waits for the desktop to come back.
    pub fn is_waiting(&self) -> bool {
        let mut status = lock(&self.shared.status);
        let mut states = [Direction::Download, Direction::Upload].map(|direction| {
            let (progress, problem) = status.transfer(direction);
            progress.is_some().then_some(problem.is_some())
        });
        states.iter().any(Option::is_some) && states.iter_mut().all(|waiting| waiting.unwrap_or(true))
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

    /// The remote control for the desktop's player.
    pub fn remote(&self) -> &Arc<Remote> {
        &self.shared.remote
    }

    /// Lyrics of `track`. See [`Client::lyrics`].
    pub fn lyrics(&self, track: i64) -> Result<Option<Lyrics>> {
        match self.shared.client() {
            Some(client) => client.lyrics(track),
            None => Ok(self.shared.library.lyrics(track)?),
        }
    }

    /// The cover of `track` in its full size. See [`Client::picture`].
    pub fn picture(&self, track: i64) -> Result<Option<Vec<u8>>> {
        match self.shared.client() {
            Some(client) => client.picture(track),
            None => Ok(self.shared.library.picture(track)?),
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        lock(&self.shared.work).stop = true;
        self.shared.remote.stop();
        self.shared.cancel_download.store(true, Ordering::Relaxed);
        self.shared.cancel_upload.store(true, Ordering::Relaxed);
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
    fn cancel(&self, direction: Direction) -> &AtomicBool {
        match direction {
            Direction::Download => &self.cancel_download,
            Direction::Upload => &self.cancel_upload,
        }
    }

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
            if self.library.pending_uploads().is_ok_and(|songs| !songs.is_empty()) {
                lock(&self.work).upload = true;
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

    fn remote_loop(&self) {
        while self.remote.wait_until_needed(|| self.client().is_some()) {
            if let Some(client) = self.client() {
                let result = client.control(&self.remote);
                self.remote.wait_for_retry(&result);
            }
        }
    }

    fn transfer_loop(&self, direction: Direction) {
        loop {
            {
                let mut work = lock(&self.work);
                while !*work.transfer(direction) && !work.stop {
                    work = self.wake.wait(work).unwrap_or_else(|e| e.into_inner());
                }
                if work.stop {
                    return;
                }
                *work.transfer(direction) = false;
                self.cancel(direction).store(false, Ordering::Relaxed);
            }
            if let Some(client) = self.client() {
                self.transfer(&client, direction);
            }
        }
    }

    fn transfer(&self, client: &Arc<Client>, direction: Direction) {
        let queue = || self.library.pending_uploads().unwrap_or_default();
        let before = if direction == Direction::Upload { queue() } else { Vec::new() };
        let mut retries = 0;
        let mut last_progress = Instant::now();
        loop {
            let seen = Mutex::new((Instant::now(), DownloadProgress::default()));
            let report_progress = |progress: DownloadProgress| {
                let (at, last) = &mut *lock(&seen);
                if progress.tracks_done < progress.tracks_total
                    && (last.tracks_total == 0 || at.elapsed() > PROGRESS_INTERVAL)
                {
                    let finished = progress.tracks_done > last.tracks_done;
                    (*at, *last) = (Instant::now(), progress);
                    self.change_for(client, |status| {
                        status.track_version += u64::from(finished);
                        let (shown, problem) = status.transfer(direction);
                        *shown = Some(progress);
                        if progress.bytes_done > 0 {
                            *problem = None;
                        }
                    });
                }
            };
            let result = match direction {
                Direction::Download => client.download_pending(&self.cancel_download, &report_progress),
                Direction::Upload => client.upload_pending(&self.cancel_upload, &report_progress),
            };
            if lock(&seen).1.bytes_done > 0 {
                (retries, last_progress) = (0, Instant::now());
            }
            let problem = match result {
                Ok(report) => match report.failed.first() {
                    Some((_, reason)) if !report.cancelled => {
                        let verb = if direction == Direction::Download { "downloaded" } else { "copied" };
                        Some(Problem::Other(format!("{} not {verb}: {reason}", report.failed.len())))
                    }
                    _ => None,
                },
                Err(Error::Unreachable) if last_progress.elapsed() < GIVE_UP_AFTER => {
                    self.change_for(client, |status| {
                        *status.transfer(direction).1 = Some(Problem::Unreachable);
                        status.track_version += 1;
                    });
                    if self.wait_for_retry(direction, RETRY_AFTER[retries.min(RETRY_AFTER.len() - 1)]) {
                        retries += 1;
                        continue;
                    }
                    None
                }
                Err(Error::Cancelled) => None,
                Err(e) => Some(e.into()),
            };
            if direction == Direction::Download {
                client.delete_partial_downloads();
            }
            self.change_for(client, |status| {
                let (progress, shown) = status.transfer(direction);
                (*progress, *shown) = (None, problem);
                status.track_version += 1;
            });
            let left: HashSet<i64> = queue().iter().map(|song| song.track).collect();
            if before.iter().any(|song| !left.contains(&song.track)) {
                // Ties the songs to their copies, and sends their ratings and playlists.
                lock(&self.work).sync = true;
                self.wake.notify_all();
            }
            return;
        }
    }

    /// Returns false if the downloads were stopped meanwhile. A sync that worked ends the wait.
    fn wait_for_retry(&self, direction: Direction, duration: Duration) -> bool {
        let until = Instant::now() + duration;
        let mut work = lock(&self.work);
        loop {
            if self.cancel(direction).load(Ordering::Relaxed) || work.stop {
                return false;
            }
            let left = until.saturating_duration_since(Instant::now());
            if *work.transfer(direction) || left.is_zero() {
                *work.transfer(direction) = false;
                return true;
            }
            work = self.wake.wait_timeout(work, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
