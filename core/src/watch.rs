use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::{Library, Result, ScanReport};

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

enum Message {
    Changed,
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
        let system = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            // Our own reads show up as access events. Reacting to them would scan forever.
            // Errors mean that events were lost, so they count as a change.
            if !matches!(&event, Ok(e) if matches!(e.kind, EventKind::Access(_))) {
                let _ = events.send(Message::Changed);
            }
        })?;
        let cancel = Arc::new(AtomicBool::new(false));
        let mut worker = Worker {
            library: self.clone(),
            system,
            watched: HashSet::new(),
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

struct Worker {
    library: Arc<Library>,
    system: RecommendedWatcher,
    watched: HashSet<String>,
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
                Err(RecvTimeoutError::Timeout) => {
                    if !self.update_folders() {
                        continue;
                    }
                }
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
            let result = self.library.scan(&self.cancel, &|_| {});
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            on_scan(result);
        }
    }

    /// Returns false when told to stop.
    fn wait_until_quiet(&self) -> bool {
        let deadline = Instant::now() + self.timing.at_most;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.inbox.recv_timeout(self.timing.quiet.min(left)) {
                Ok(Message::Changed) if !left.is_zero() => {}
                Ok(Message::Changed) | Err(RecvTimeoutError::Timeout) => return true,
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    /// Starts and stops watching so that it matches the library's folders. Returns true if
    /// anything changed.
    fn update_folders(&mut self) -> bool {
        let Ok(folders) = self.library.folders() else {
            return false;
        };
        let present: HashSet<String> = folders.into_iter().filter(|f| Path::new(f).is_dir()).collect();
        let mut changed = false;
        for gone in self.watched.difference(&present) {
            let _ = self.system.unwatch(Path::new(gone));
            changed = true;
        }
        self.watched.retain(|f| present.contains(f));
        for folder in present {
            if !self.watched.contains(&folder)
                && self.system.watch(Path::new(&folder), RecursiveMode::Recursive).is_ok()
            {
                self.watched.insert(folder);
                changed = true;
            }
        }
        changed
    }
}
