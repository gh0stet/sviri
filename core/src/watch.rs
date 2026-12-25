use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::index::is_system_file;
use crate::{Library, Result, ScanReport, tags};

#[derive(Debug, Clone, Copy)]
pub struct WatchTiming {
    /// Scan once nothing has changed for this long.
    pub quiet: Duration,
    /// Scan after this long even if changes keep coming, as during a big copy.
    pub at_most: Duration,
    /// How often to look for folders that were added, or were on an unplugged drive.
    pub recheck: Duration,
}

impl Default for WatchTiming {
    fn default() -> Self {
        Self {
            quiet: Duration::from_secs(2),
            at_most: Duration::from_secs(30),
            recheck: Duration::from_secs(10),
        }
    }
}

/// How long to wait for a disk to say whether a folder is there.
const PATIENCE: Duration = Duration::from_secs(20);

/// A folder that the system stopped watching this often is left alone.
const MAX_LOSSES: u32 = 3;

enum Message {
    Changed,
    /// The system no longer watches these folders.
    Lost(Vec<PathBuf>),
    Stop,
}

/// Keeps the library up to date until it is dropped.
pub struct FolderWatcher {
    messages: Sender<Message>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Library {
    /// Watches all folders and scans when something in them changes. Folders that are added,
    /// removed or plugged in later are picked up too.
    ///
    /// A change triggers a full scan. That is simpler than following single events, which systems
    /// drop or merge, and cheap: an unchanged file costs one lookup.
    pub fn watch(
        self: &Arc<Self>,
        timing: WatchTiming,
        on_scan: impl Fn(Result<ScanReport>) + Send + 'static,
    ) -> Result<FolderWatcher> {
        let (messages, inbox) = channel();
        let events = messages.clone();
        let library = self.clone();
        let system = notify::recommended_watcher(move |event: notify::Result<Event>| {
            let _ = match event {
                Ok(event) if !library.concerns_music(&event) => Ok(()),
                Ok(_) => events.send(Message::Changed),
                Err(e) => events.send(Message::Lost(e.paths)),
            };
        })?;
        let cancel = Arc::new(AtomicBool::new(false));
        let mut worker = Worker {
            library: self.clone(),
            system,
            seen: HashMap::new(),
            cancel: cancel.clone(),
            timing,
            inbox,
        };
        // Before returning, so that no change after this call is missed.
        worker.update_folders();
        let thread =
            std::thread::Builder::new().name("folder-watch".into()).spawn(move || worker.run(&on_scan))?;
        Ok(FolderWatcher { messages, cancel, thread: Some(thread) })
    }

    /// Whether a scan could find something new after `event`. On a whole drive, programs write
    /// files all the time.
    fn concerns_music(&self, event: &Event) -> bool {
        // Our own reads show up as access events. Reacting to them would scan forever.
        if matches!(event.kind, EventKind::Access(_)) {
            return false;
        }
        // The system lost track of what happened.
        if event.need_rescan() || event.paths.is_empty() {
            return true;
        }
        event.paths.iter().any(|path| {
            if path.iter().any(is_system_file) {
                return false;
            }
            if tags::is_audio(path) || tags::is_cover(path) {
                return true;
            }
            match event.kind {
                // Windows reports a folder as modified whenever a file in it is.
                EventKind::Modify(ModifyKind::Any | ModifyKind::Data(_) | ModifyKind::Metadata(_)) => false,
                // A folder can arrive and leave with songs in it.
                _ if path.is_dir() => true,
                _ => !path.exists() && self.has_tracks_in(path),
            }
        })
    }

    fn has_tracks_in(&self, folder: &Path) -> bool {
        let Some(start) = folder.join("").to_str().map(str::to_owned) else { return true };
        // The first text that comes after all that begin with `start`.
        let end = format!("{start}\u{10ffff}");
        self.ids("SELECT id FROM tracks WHERE path > ?1 AND path < ?2 AND missing = 0 LIMIT 1", [start, end])
            .is_ok_and(|ids| !ids.is_empty())
    }
}

impl Drop for FolderWatcher {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self.messages.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the watcher knows about a folder that is connected.
#[derive(Default)]
struct Seen {
    serial: Option<u32>,
    /// Only for removable disks, which are not watched: Windows does not let the user remove a
    /// stick safely while a program watches it. Their free space tells when files were copied.
    free_bytes: Option<u64>,
    /// The free space has changed, and may still be changing.
    settling: bool,
    watched: bool,
    losses: u32,
}

struct Worker {
    library: Arc<Library>,
    system: RecommendedWatcher,
    seen: HashMap<String, Seen>,
    cancel: Arc<AtomicBool>,
    timing: WatchTiming,
    inbox: Receiver<Message>,
}

impl Worker {
    fn run(&mut self, on_scan: &dyn Fn(Result<ScanReport>)) {
        loop {
            match self.inbox.recv_timeout(self.timing.recheck) {
                Ok(Message::Changed) => {
                    if !self.wait_until_quiet() {
                        return;
                    }
                    self.update_folders();
                }
                Ok(Message::Lost(folders)) => {
                    self.lose(&folders);
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {
                    if !self.update_folders() {
                        continue;
                    }
                }
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.library.scan_stopped() {
                continue;
            }
            let result = self.library.rescan(&self.cancel, &|_| {});
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            // If the user stopped it, or asked for a scan of their own, that one has the news.
            if !matches!(&result, Ok(report) if report.cancelled) {
                on_scan(result);
            }
        }
    }

    /// Returns false when told to stop.
    fn wait_until_quiet(&mut self) -> bool {
        let deadline = Instant::now() + self.timing.at_most;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.inbox.recv_timeout(self.timing.quiet.min(left)) {
                Ok(Message::Lost(folders)) => self.lose(&folders),
                Ok(Message::Changed) if !left.is_zero() => {}
                Ok(Message::Changed) | Err(RecvTimeoutError::Timeout) => return true,
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    /// The next check watches the folders again, if they are still there.
    fn lose(&mut self, folders: &[PathBuf]) {
        for (path, seen) in &mut self.seen {
            if seen.watched && (folders.is_empty() || folders.iter().any(|f| f == Path::new(path))) {
                let _ = self.system.unwatch(Path::new(path));
                seen.watched = false;
                seen.losses += 1;
            }
        }
    }

    /// Looks at which folders are connected, and watches them. Returns true if that calls for a scan.
    fn update_folders(&mut self) -> bool {
        let folders = {
            // A running scan looks at the folders too, and they must not move under it.
            let Ok(_guard) = self.library.scanning.try_lock() else { return false };
            let Ok(folders) = self.library.find_folders(PATIENCE) else { return false };
            folders
        };
        let mut before = std::mem::take(&mut self.seen);
        // The last scan can have seen something else, even if this has not.
        let mut changed =
            folders.iter().any(|folder| folder.connected == self.library.is_unavailable(&folder.path));
        for folder in folders.into_iter().filter(|folder| folder.connected) {
            let serial = folder.disk.as_ref().map(|disk| disk.serial);
            let free_bytes = folder.disk.filter(|disk| disk.removable).map(|disk| disk.free_bytes);
            let old = before.remove(&folder.path);
            let mut seen = match old {
                Some(seen) if seen.serial == serial => seen,
                other => {
                    if other.is_some_and(|other| other.watched) {
                        let _ = self.system.unwatch(Path::new(&folder.path));
                    }
                    changed = true;
                    Seen { serial, free_bytes, ..Seen::default() }
                }
            };
            if seen.free_bytes != free_bytes {
                seen.free_bytes = free_bytes;
                seen.settling = true;
            } else if std::mem::take(&mut seen.settling) {
                changed = true;
            }
            if free_bytes.is_none()
                && !seen.watched
                && seen.losses < MAX_LOSSES
                && self.system.watch(Path::new(&folder.path), RecursiveMode::Recursive).is_ok()
            {
                seen.watched = true;
                changed = true;
            }
            self.seen.insert(folder.path, seen);
        }
        for (gone, seen) in before {
            if seen.watched {
                let _ = self.system.unwatch(Path::new(&gone));
            }
            changed = true;
        }
        changed
    }
}
