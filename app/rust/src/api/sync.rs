use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::{Context, Result, anyhow};
use flutter_rust_bridge::frb;
use music_core::{Library, Lyrics, Track};
use music_sync::{Activity, Error, Phone, PhoneStatus, Problem, Server, ServerEvent};
use qrcodegen::{QrCode, QrCodeEcc};

use super::library::MusicLibrary;
use crate::frb_generated::StreamSink;

/// A paired phone.
pub struct PairedPhone {
    pub id: String,
    pub name: String,
    /// Unix time in milliseconds.
    pub paired_at_ms: i64,
}

pub struct PairingQr {
    /// What the QR code says.
    pub text: String,
    /// Modules per side.
    pub size: u32,
    /// Row by row, true is black.
    pub modules: Vec<bool>,
    pub expires_in_ms: i64,
}

pub enum SyncServerEvent {
    /// The list of phones changed because of something a phone did.
    PhonesChanged,
    /// A phone brought changes to playlists, ratings or plays.
    LibraryChanged,
}

type Events = Arc<Mutex<Option<StreamSink<SyncServerEvent>>>>;

/// Shares the desktop's library with paired phones on the local network.
#[frb(opaque)]
pub struct SyncServer {
    server: Mutex<Option<Server>>,
    events: Events,
}

impl SyncServer {
    /// `name` is what phones show for this computer.
    pub fn start(library: &MusicLibrary, data_dir: String, name: String) -> Result<SyncServer> {
        let events = Events::default();
        let sink = events.clone();
        let server = Server::start(
            library.library.clone(),
            &Path::new(&data_dir).join("sync"),
            &name,
            move |event| {
                if let Some(sink) = &*lock(&sink) {
                    let _ = sink.add(match event {
                        ServerEvent::Paired(_) | ServerEvent::Unpaired => SyncServerEvent::PhonesChanged,
                        ServerEvent::LibraryChanged => SyncServerEvent::LibraryChanged,
                    });
                }
            },
        )?;
        Ok(Self { server: Mutex::new(Some(server)), events })
    }

    pub fn events(&self, events: StreamSink<SyncServerEvent>) {
        *lock(&self.events) = Some(events);
    }

    /// Closes the port and ends all transfers.
    pub fn stop(&self) {
        let server = lock(&self.server).take();
        drop(server);
        *lock(&self.events) = None;
    }

    /// Lets one phone pair. An earlier code stops working.
    pub fn new_pairing_code(&self) -> Result<PairingQr> {
        let code = self.with(Server::new_pairing_code)??;
        let qr = QrCode::encode_text(&code.text, QrCodeEcc::Low).context("the pairing code is too long")?;
        let size = qr.size();
        Ok(PairingQr {
            text: code.text,
            size: size as u32,
            modules: (0..size * size).map(|i| qr.get_module(i % size, i / size)).collect(),
            expires_in_ms: code.expires_in.as_millis() as i64,
        })
    }

    #[frb(sync)]
    pub fn cancel_pairing(&self) {
        let _ = self.with(Server::cancel_pairing);
    }

    #[frb(sync)]
    pub fn phones(&self) -> Vec<PairedPhone> {
        let devices = self.with(Server::devices).unwrap_or_default().into_iter();
        let phone = |d: music_sync::Device| PairedPhone {
            id: d.id,
            name: d.name,
            paired_at_ms: d.paired_at as i64 * 1000,
        };
        devices.map(phone).collect()
    }

    /// The phone keeps what it has downloaded.
    pub fn remove_phone(&self, id: String) -> Result<()> {
        Ok(self.with(|server| server.remove_device(&id))??)
    }

    fn with<T>(&self, action: impl FnOnce(&Server) -> T) -> Result<T> {
        Ok(action(lock(&self.server).as_ref().context("sync is off")?))
    }
}

pub enum ProblemKind {
    /// The computer is off, asleep, not sharing, or on another network.
    Unreachable,
    /// The computer has removed this phone.
    NotPaired,
    /// The pairing code was already used or has expired.
    CodeRefused,
    Other,
}

pub struct SyncProblem {
    pub kind: ProblemKind,
    /// Technical, in English.
    pub text: String,
}

pub struct DownloadState {
    pub tracks_done: u32,
    pub tracks_total: u32,
    pub bytes_done: i64,
    pub bytes_total: i64,
}

pub struct PhoneState {
    /// Name of the paired computer.
    pub computer: Option<String>,
    pub syncing: bool,
    /// How far looking for songs that are on both devices has come, 0 to 1.
    pub comparing: Option<f64>,
    /// Unix time in milliseconds of the last sync that worked.
    pub synced_at_ms: Option<i64>,
    pub sync_problem: Option<SyncProblem>,
    /// Set while downloads run or wait for the computer to come back.
    pub download: Option<DownloadState>,
    pub download_problem: Option<SyncProblem>,
    pub downloaded: u32,
    pub downloaded_bytes: i64,
    pub not_downloaded: u32,
    pub not_downloaded_bytes: i64,
    pub waiting: u32,
    /// Goes up when lists have to be read again.
    pub list_version: i64,
    /// Goes up when lists are the same, but the state of some tracks is not.
    pub track_version: i64,
}

/// The phone that this app is, with the folder of its library. Not owned by the UI, because music
/// and downloads go on when Android closes that.
static PHONE: Mutex<Option<(PathBuf, Arc<Phone>)>> = Mutex::new(None);

/// Music from the paired computer. Its methods are safe to call at any time.
#[frb(opaque)]
pub struct PhoneSync {
    phone: Arc<Phone>,
    library: Arc<Library>,
}

impl PhoneSync {
    pub fn open(library: &MusicLibrary, data_dir: String) -> Result<PhoneSync> {
        let mut current = lock(&PHONE);
        let dir = PathBuf::from(data_dir);
        let phone = match &*current {
            Some((d, phone)) if *d == dir => phone.clone(),
            _ => {
                let downloads = dir.join("downloads");
                let phone = Phone::open(library.library.clone(), &dir.join("sync"), &downloads)?;
                let phone = Arc::new(phone);
                *current = Some((dir, phone.clone()));
                phone
            }
        };
        Ok(Self { phone, library: library.library.clone() })
    }

    /// Sends the state now and after every change. A second call ends the first stream.
    pub fn updates(&self, updates: StreamSink<PhoneState>) {
        self.phone.listen(move |status| {
            // Fails when the UI is gone.
            let _ = updates.add(state(status));
        });
    }

    /// Pairs with the computer that shows the QR code with this text. Returns why it did not work.
    pub fn pair(&self, code: String, phone_name: String) -> Option<SyncProblem> {
        let e = self.phone.pair(&code, &phone_name).err()?;
        let kind = match e {
            Error::Unreachable => ProblemKind::Unreachable,
            Error::PairingRefused => ProblemKind::CodeRefused,
            _ => ProblemKind::Other,
        };
        Some(SyncProblem { kind, text: e.to_string() })
    }

    pub fn unpair(&self) -> Result<()> {
        Ok(self.phone.unpair()?)
    }

    /// Syncs in the background, then continues with downloads.
    #[frb(sync)]
    pub fn sync(&self) {
        self.phone.sync();
    }

    /// Downloads tracks. Those that are already on the phone are left alone.
    pub fn download(&self, ids: Vec<i64>) -> Result<()> {
        Ok(self.phone.set_offline(&ids, true)?)
    }

    pub fn download_all(&self) -> Result<()> {
        Ok(self.phone.download_all()?)
    }

    pub fn remove_downloads(&self, ids: Vec<i64>) -> Result<()> {
        Ok(self.phone.set_offline(&ids, false)?)
    }

    pub fn remove_all_downloads(&self) -> Result<()> {
        let mut tracks = self.library.downloaded_tracks()?;
        tracks.extend(self.library.pending_downloads()?);
        let ids: Vec<i64> = tracks.into_iter().map(|t| t.id).collect();
        Ok(self.phone.set_offline(&ids, false)?)
    }

    pub fn cancel_downloads(&self) -> Result<()> {
        Ok(self.phone.cancel_downloads()?)
    }
}

/// For the parts of the Android app that work without Flutter.
#[cfg(target_os = "android")]
pub(crate) fn phone() -> Option<Arc<Phone>> {
    lock(&PHONE).as_ref().map(|(_, phone)| phone.clone())
}

/// What the player needs for `track`, if that is not simply its path.
pub(crate) fn playback_source(library: &Arc<Library>, track: &Track) -> Option<String> {
    if !track.path.starts_with("remote:") {
        return None;
    }
    let current = lock(&PHONE);
    let (_, phone) = current.as_ref().filter(|(_, phone)| phone.uses(library))?;
    phone.playback_source(track.id).ok()
}

/// Lyrics of a track, from the paired computer if they are not on this device.
pub(crate) fn lyrics(library: &Arc<Library>, track: i64) -> Result<Option<Lyrics>> {
    let current = lock(&PHONE);
    let phone = current.as_ref().filter(|(_, phone)| phone.uses(library)).map(|(_, phone)| phone.clone());
    // Asking the computer can take seconds.
    drop(current);
    let Some(phone) = phone else { return Ok(library.lyrics(track)?) };
    phone.lyrics(track).map_err(|e| match e {
        Error::Unreachable => anyhow!("The lyrics are on your computer, which is out of reach"),
        // An old one does not know the request.
        Error::NotFound => anyhow!("Update the app on your computer to see the lyrics here"),
        e => e.into(),
    })
}

fn state(status: PhoneStatus) -> PhoneState {
    let problem = |problem: Option<Problem>| {
        problem.map(|problem| match problem {
            Problem::Unreachable => {
                SyncProblem { kind: ProblemKind::Unreachable, text: Error::Unreachable.to_string() }
            }
            Problem::NotPaired => {
                SyncProblem { kind: ProblemKind::NotPaired, text: Error::NotPaired.to_string() }
            }
            Problem::Other(text) => SyncProblem { kind: ProblemKind::Other, text },
        })
    };
    PhoneState {
        computer: status.desktop,
        syncing: status.activity == Activity::Syncing,
        comparing: match status.activity {
            Activity::Comparing { done, total } => Some(done as f64 / total.max(1) as f64),
            _ => None,
        },
        synced_at_ms: status.synced_at.map(|at| at as i64),
        sync_problem: problem(status.sync_problem),
        download: status.download.map(|d| DownloadState {
            tracks_done: d.tracks_done as u32,
            tracks_total: d.tracks_total as u32,
            bytes_done: d.bytes_done as i64,
            bytes_total: d.bytes_total as i64,
        }),
        download_problem: problem(status.download_problem),
        downloaded: status.offline.downloaded as u32,
        downloaded_bytes: status.offline.downloaded_bytes,
        not_downloaded: status.offline.not_downloaded as u32,
        not_downloaded_bytes: status.offline.not_downloaded_bytes,
        waiting: status.offline.waiting as u32,
        list_version: status.list_version as i64,
        track_version: status.track_version as i64,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
