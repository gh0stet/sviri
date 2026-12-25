//! The phone side.

use std::collections::HashSet;
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{StreamExt, TryStreamExt};
use hyper::Method;
use music_core::{CatalogChanges, Library, Lyrics, OwnFileCandidate, RemoteTrack, Sound, SyncSide};
use tokio::runtime::Runtime;

use crate::connection::{Desktop, Pairing, protocol, read};
use crate::control::{Remote, run_link};
use crate::local::LocalServer;
use crate::pairing::Invitation;
use crate::server::{Exchange, PairAnswer, PairRequest, is_cover_key};
use crate::state::{load, save};
use crate::transfer::{download, fetch_lyrics, partial_dir};
use crate::upload::upload;
use crate::{Error, Result};

const PARALLEL_COVERS: usize = 6;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Tracks that are new or changed.
    pub changed: usize,
    pub removed: usize,
    /// Tracks waiting for [`Client::download_pending`].
    pub to_download: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DownloadProgress {
    pub tracks_done: usize,
    pub tracks_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DownloadReport {
    pub done: usize,
    /// Tracks that could not be transferred, with the reason. Downloads stay pending, and so do
    /// uploads that are worth another try.
    pub failed: Vec<(i64, String)>,
    pub cancelled: bool,
}

/// A phone that is paired with a desktop.
pub struct Client {
    library: Arc<Library>,
    desktop: Arc<Desktop>,
    file: PathBuf,
    downloads: PathBuf,
    local: LocalServer,
    syncing: Mutex<()>,
    matching: Mutex<()>,
    downloading: Mutex<()>,
    uploading: Mutex<()>,
    /// Ends everything that is running, and lets nothing new start.
    closed: AtomicBool,
    runtime: Option<Runtime>,
}

impl Client {
    /// Pairs with the desktop whose QR code says `code`. `dir` keeps the pairing, `downloads` the
    /// offline music.
    pub fn pair(
        library: Arc<Library>,
        dir: &Path,
        downloads: &Path,
        code: &str,
        device_name: &str,
    ) -> Result<Self> {
        let invitation = Invitation::parse(code)?;
        std::fs::create_dir_all(dir)?;
        let file = dir.join("pairing.json");
        let runtime = runtime()?;
        let open = Pairing::new(&invitation.fingerprint, invitation.addresses);
        let desktop = Desktop::new(file.clone(), open)?;
        let request = PairRequest {
            secret: invitation.secret,
            device_id: library.device_id()?,
            device_name: device_name.to_owned(),
        };
        let answer: PairAnswer = runtime.block_on(desktop.post_json("/v1/pair", &request))?;
        let pairing = desktop.pairing().accepted(answer.server_name, answer.token);
        save(&file, &pairing)?;
        Self::new(library, file, downloads, pairing, runtime)
    }

    /// The desktop paired earlier. `None` if there is none.
    pub fn open(library: Arc<Library>, dir: &Path, downloads: &Path) -> Result<Option<Self>> {
        let file = dir.join("pairing.json");
        let Some(pairing) = load(&file)? else { return Ok(None) };
        Self::new(library, file, downloads, pairing, runtime()?).map(Some)
    }

    fn new(
        library: Arc<Library>,
        file: PathBuf,
        downloads: &Path,
        pairing: Pairing,
        runtime: Runtime,
    ) -> Result<Self> {
        std::fs::create_dir_all(partial_dir(downloads))?;
        tidy(&library, downloads)?;
        let desktop = Arc::new(Desktop::new(file.clone(), pairing)?);
        let local = runtime.block_on(LocalServer::start(desktop.clone(), library.clone()))?;
        Ok(Self {
            library,
            desktop,
            file,
            downloads: downloads.to_owned(),
            local,
            syncing: Mutex::new(()),
            matching: Mutex::new(()),
            downloading: Mutex::new(()),
            uploading: Mutex::new(()),
            closed: AtomicBool::new(false),
            runtime: Some(runtime),
        })
    }

    /// Deletes the partial copies of downloads that the user gave up on.
    pub(crate) fn delete_partial_downloads(&self) {
        let _guard = lock(&self.downloading);
        if self.library.pending_downloads().is_ok_and(|pending| pending.is_empty())
            && let Ok(entries) = std::fs::read_dir(partial_dir(&self.downloads))
        {
            entries.flatten().for_each(|entry| drop(std::fs::remove_file(entry.path())));
        }
    }

    /// Name of the desktop, for the user.
    pub fn server_name(&self) -> String {
        self.desktop.pairing().server_name
    }

    /// Tells the client where the desktop is, when the platform's own service discovery found it.
    /// A wrong address does no harm.
    pub fn set_addresses(&self, addresses: Vec<SocketAddrV4>) -> Result<()> {
        self.desktop.set_addresses(addresses)
    }

    /// Exchanges all changes with the desktop.
    pub fn sync(&self) -> Result<SyncReport> {
        self.sync_with(&|_| {})
    }

    /// Like [`Client::sync`]. Calls `music_ready` when the lists are up to date and only covers
    /// are still missing, which can take a while the first time.
    pub fn sync_with(&self, music_ready: &(dyn Fn(&SyncReport) + Sync)) -> Result<SyncReport> {
        let _guard = lock(&self.syncing);
        self.run(&self.closed, async {
            let mut report = self.sync_catalog().await?;
            self.exchange_user_changes().await?;
            report.to_download = self.library.pending_downloads()?.len();
            music_ready(&report);
            self.fetch_covers().await?;
            Ok(report)
        })
    }

    /// Runs `work` until it ends or `cancel` is set.
    fn run<T>(&self, cancel: &AtomicBool, work: impl Future<Output = Result<T>>) -> Result<T> {
        let flags = [cancel, &self.closed];
        self.runtime().block_on(async {
            tokio::select! {
                biased;
                () = cancelled(&flags) => Err(Error::Cancelled),
                result = work => result,
            }
        })
    }

    /// Keeps `remote` connected to the desktop's player. Returns when the connection breaks or is
    /// not needed any more.
    pub(crate) fn control(&self, remote: &Arc<Remote>) -> Result<()> {
        self.run(&self.closed, run_link(remote, &self.desktop))
    }

    /// Ends everything this client is doing. It cannot be used afterwards.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
    }

    /// Finds songs that the user already has on this device as well, and makes one track out of
    /// each pair. The sound must be the same, bit for bit, but the tags may differ. Returns how
    /// many were merged. Tracks from the desktop can disappear from lists, so reload them.
    ///
    /// Call it after [`Client::sync`], in the background: both devices have to read the files in
    /// full, which takes long the first time. It can be cancelled, and continues with the rest
    /// next time. Does nothing if the app on the desktop is too old for it. `progress` gets the
    /// number of pairs done and in total.
    pub fn merge_own_files(
        &self,
        cancel: &AtomicBool,
        progress: &(dyn Fn(usize, usize) + Sync),
    ) -> Result<usize> {
        let _guard = lock(&self.matching);
        let pairs = self.library.own_file_candidates()?;
        let (mut merged, mut outcome) = (HashSet::new(), Ok(()));
        for (done, pair) in pairs.iter().enumerate() {
            progress(done, pairs.len());
            // The song of an earlier pair, which was a better match.
            if merged.contains(&pair.track) || merged.contains(&pair.remote_track) {
                continue;
            }
            match self.run(cancel, self.sounds_same(pair)) {
                Ok(Some(true)) if self.library.merge_own_file(pair)? => {
                    merged.extend([pair.track, pair.remote_track]);
                }
                Ok(_) | Err(Error::Unavailable) => {}
                // An old desktop knows no sounds. Or it lost the track a moment ago, and then the
                // next sync takes care of the rest.
                Err(Error::Cancelled | Error::NotFound) => break,
                Err(e) => {
                    outcome = Err(e);
                    break;
                }
            }
        }
        outcome?;
        progress(pairs.len(), pairs.len());
        if !merged.is_empty() {
            // The desktop now gets the ratings and playlists of the merged files.
            let _guard = lock(&self.syncing);
            self.run(&self.closed, self.exchange_user_changes())?;
        }
        Ok(merged.len() / 2)
    }

    /// `None` if one of the two is not the file that the library knows.
    async fn sounds_same(&self, pair: &OwnFileCandidate) -> Result<Option<bool>> {
        let (library, track) = (self.library.clone(), pair.track);
        let here = tokio::task::spawn_blocking(move || library.own_sound(track));
        let there = async {
            if let Some(sound) = self.library.known_sound(pair.remote_track, &pair.remote_version)? {
                return Ok::<_, Error>(Some(sound));
            }
            let there: Sound = self.desktop.get_json(&format!("/v1/tracks/{}/sound", pair.remote_id)).await?;
            if there.version != pair.remote_version {
                return Ok(None);
            }
            self.library.save_sound(pair.remote_track, &there)?;
            Ok(Some(there.sound))
        };
        let (here, there) = tokio::join!(here, there);
        // A file that cannot be read is no reason to give up on the others.
        let (Ok(Some(here)), Some(there)) = (here.map_err(protocol)?, there?) else { return Ok(None) };
        Ok((here.version == pair.file_version).then(|| here.sound == there))
    }

    /// Lyrics of a track. Asks the desktop for those that are not on this device, and remembers
    /// its answer. When it cannot be asked, the last answer counts, and without one this fails.
    pub fn lyrics(&self, track: i64) -> Result<Option<Lyrics>> {
        let remote = self.library.remote_track(track)?;
        let here = self.library.lyrics(track);
        let Some(RemoteTrack { remote_id: Some(id), file, .. }) = remote else { return Ok(here?) };
        // Lyrics that are only on the desktop can have changed there.
        if file.is_some() && matches!(here, Ok(Some(_))) {
            return Ok(here?);
        }
        match self.run(&self.closed, fetch_lyrics(&self.desktop, &self.library, track, id)) {
            Ok(lyrics) => Ok(lyrics),
            Err(_) if self.library.remote_lyrics(track)?.is_some() => Ok(here?),
            Err(e) => Err(e),
        }
    }

    /// The cover of a track in its full size, still encoded. `None` if it has none or the desktop
    /// cannot be asked.
    pub fn picture(&self, track: i64) -> Result<Option<Vec<u8>>> {
        if let Some(picture) = self.library.picture(track)? {
            return Ok(Some(picture));
        }
        // A download lacks a picture that was next to the song and not in it.
        let Some(id) = self.library.remote_track(track)?.and_then(|t| t.remote_id) else { return Ok(None) };
        let answer = async { read(self.desktop.get(&format!("/v1/tracks/{id}/picture"), &[]).await?).await };
        Ok(self.run(&self.closed, answer).ok().map(Into::into))
    }

    /// Downloads everything that is marked with [`Library::set_offline`]. Stops when the desktop
    /// is out of reach. The next call continues where this one ended.
    pub fn download_pending(
        &self,
        cancel: &AtomicBool,
        progress: &(dyn Fn(DownloadProgress) + Sync),
    ) -> Result<DownloadReport> {
        let _guard = lock(&self.downloading);
        let tracks = self.library.pending_downloads()?;
        let mut state = DownloadProgress {
            tracks_total: tracks.len(),
            bytes_total: tracks.iter().map(|t| t.size as u64).sum(),
            ..DownloadProgress::default()
        };
        let mut report = DownloadReport::default();
        progress(state);
        for track in &tracks {
            let bytes = AtomicU64::new(0);
            let received = |count| {
                let bytes = bytes.fetch_add(count, Ordering::Relaxed) + count;
                // A file that is fetched twice must not count twice.
                progress(DownloadProgress {
                    bytes_done: state.bytes_done + bytes.min(track.size as u64),
                    ..state
                });
            };
            let work = download(&self.desktop, &self.library, &self.downloads, track, &received);
            match self.run(cancel, work) {
                Ok(()) => report.done += 1,
                Err(Error::Cancelled) => {
                    report.cancelled = true;
                    break;
                }
                Err(e) if e.ends_downloads() => return Err(e),
                Err(e) => report.failed.push((track.id, e.to_string())),
            }
            state.tracks_done += 1;
            state.bytes_done += track.size as u64;
            progress(state);
        }
        Ok(report)
    }

    /// Copies everything that is marked with [`Library::queue_uploads`] to the desktop. Stops when
    /// it is out of reach, or cannot take more. The next call continues where this one ended.
    ///
    /// Call [`Client::sync`] and [`Client::merge_own_files`] afterwards. They make one track out of
    /// each song and its copy, and send its ratings, plays and places in playlists.
    pub fn upload_pending(
        &self,
        cancel: &AtomicBool,
        progress: &(dyn Fn(DownloadProgress) + Sync),
    ) -> Result<DownloadReport> {
        let _guard = lock(&self.uploading);
        let songs = self.library.pending_uploads()?;
        let mut state = DownloadProgress {
            tracks_total: songs.len(),
            bytes_total: songs.iter().map(|s| s.size as u64).sum(),
            ..DownloadProgress::default()
        };
        let mut report = DownloadReport::default();
        progress(state);
        for song in &songs {
            let bytes = AtomicU64::new(0);
            let sent = |count| {
                let bytes = bytes.fetch_add(count, Ordering::Relaxed) + count;
                // A file that is sent twice must not count twice.
                progress(DownloadProgress {
                    bytes_done: state.bytes_done + bytes.min(song.size as u64),
                    ..state
                });
            };
            match self.run(cancel, upload(&self.desktop, &self.library, song, &sent)) {
                Ok(()) => {
                    self.library.finish_upload(song.track)?;
                    report.done += 1;
                }
                Err(Error::Cancelled) => {
                    report.cancelled = true;
                    break;
                }
                Err(e) if e.ends_uploads() => return Err(e),
                Err(e) => {
                    // Trying these again would end the same way.
                    if matches!(e, Error::Refused | Error::Io(_)) {
                        self.library.finish_upload(song.track)?;
                    }
                    report.failed.push((song.track, e.to_string()));
                }
            }
            state.tracks_done += 1;
            state.bytes_done += song.size as u64;
            progress(state);
        }
        Ok(report)
    }

    /// What to give the player: the path of a file, or a URL on this device that streams from the
    /// desktop. The URL stops working when this client is dropped.
    pub fn playback_source(&self, track: i64) -> Result<String> {
        match self.library.remote_track(track)? {
            None => Ok(self.library.tracks(&[track])?.pop().ok_or(Error::NotFound)?.path),
            Some(remote) => match remote.file.filter(|f| f.exists()) {
                Some(file) => Ok(file.to_string_lossy().into_owned()),
                None if remote.remote_id.is_some() => Ok(self.local.url(track, &remote.extension)),
                None => Err(Error::NotFound),
            },
        }
    }

    /// Ends the pairing and closes this client. Downloaded music stays. The desktop is told if it
    /// is in reach.
    pub fn unpair(&self) -> Result<()> {
        self.close();
        // Nothing that was still running may bring the desktop's music back afterwards.
        let _guards =
            (lock(&self.syncing), lock(&self.matching), lock(&self.downloading), lock(&self.uploading));
        let goodbye = self.desktop.send(Method::DELETE, "/v1/pairing", &[], Bytes::new());
        let _ =
            self.runtime().block_on(async { tokio::time::timeout(Duration::from_secs(3), goodbye).await });
        std::fs::remove_file(&self.file)?;
        self.library.forget_desktop()?;
        Ok(())
    }

    fn runtime(&self) -> &Runtime {
        self.runtime.as_ref().expect("only taken when dropped")
    }

    async fn sync_catalog(&self) -> Result<SyncReport> {
        let (library, cursor) = self.library.sync_position()?;
        let page = |library: String, cursor: i64| async move {
            let path = format!("/v1/catalog?library={library}&cursor={cursor}");
            self.desktop.get_json::<CatalogChanges>(&path).await
        };
        let mut all = page(library, cursor).await?;
        while all.more {
            let next = page(all.library.clone(), all.cursor).await?;
            if next.reset {
                return Err(protocol("the library was replaced during the sync"));
            }
            all.changed.extend(next.changed);
            all.removed.extend(next.removed);
            (all.cursor, all.more) = (next.cursor, next.more);
        }
        for track in &mut all.changed {
            // The key becomes part of a path.
            track.art_key = track.art_key.take().filter(|key| is_cover_key(key));
        }
        let report =
            SyncReport { changed: all.changed.len(), removed: all.removed.len(), ..SyncReport::default() };
        self.library.apply_catalog(&all)?;
        Ok(report)
    }

    async fn exchange_user_changes(&self) -> Result<()> {
        let (pulled, pushed) = self.library.exchange_position()?;
        let (changes, pushed) = self.library.user_changes_since(SyncSide::Phone, pushed)?;
        let ours = Exchange { cursor: pulled, changes };
        let theirs: Exchange = self.desktop.post_json("/v1/user-changes", &ours).await?;
        self.library.merge_user_changes(SyncSide::Phone, &theirs.changes)?;
        self.library.set_exchange_position(theirs.cursor, pushed)?;
        Ok(())
    }

    async fn fetch_covers(&self) -> Result<()> {
        futures_util::stream::iter(self.library.missing_covers()?)
            .map(|key| async move {
                match self.desktop.get(&format!("/v1/covers/{key}"), &[]).await {
                    Ok(answer) => Ok(self.library.add_cover(&key, &read(answer).await?)?),
                    // The desktop can lack one too. The track is fine without.
                    Err(Error::NotFound) => Ok(()),
                    Err(e) => Err(e),
                }
            })
            .buffer_unordered(PARALLEL_COVERS)
            .try_collect()
            .await
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

fn runtime() -> Result<Runtime> {
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    Ok(builder.worker_threads(2).thread_name("sync-client").enable_all().build()?)
}

fn lock(mutex: &Mutex<()>) -> MutexGuard<'_, ()> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ends when any of `flags` is set.
async fn cancelled(flags: &[&AtomicBool]) {
    while !flags.iter().any(|flag| flag.load(Ordering::Relaxed)) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Makes the library and the download folder agree again.
fn tidy(library: &Library, downloads: &Path) -> Result<()> {
    let mut used = HashSet::new();
    for track in library.downloaded_tracks()? {
        let Some(file) = track.file else { continue };
        let Some(name) = file.file_name() else { continue };
        // iOS moves the whole app folder on every update, so an old path can be wrong while the
        // file is still there.
        let here = downloads.join(name);
        if !here.exists() {
            // Deleted by the user or the system. It becomes pending again if it is still wanted.
            library.set_downloaded_file(track.id, None)?;
            continue;
        }
        if here != file {
            library.set_downloaded_file(track.id, Some(&here))?;
        }
        used.insert(here);
    }
    // Left behind by a crash at a bad moment.
    for entry in std::fs::read_dir(downloads)?.flatten() {
        let path = entry.path();
        if is_download(&entry.file_name().to_string_lossy()) && !used.contains(&path) {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

/// Recognizes names made by [`crate::transfer::file_name`], so that a file of the user in this
/// folder is never deleted.
fn is_download(name: &str) -> bool {
    let Some((stem, _)) = name.split_once('.') else { return false };
    let parts: Vec<&str> = stem.split('-').collect();
    let hex = |s: &str| !s.is_empty() && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    parts.len() == 3 && parts[0].parse::<i64>().is_ok() && hex(parts[1]) && hex(parts[2])
}
