use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use flutter_rust_bridge::frb;
use music_core::{Library, Lyrics, Track};
use music_sync::control::{self, Command, Connection, Output, RemoteState};
use music_sync::{Activity, DownloadProgress, Error, Phone, PhoneStatus, Problem, Server, ServerEvent};
use qrcodegen::{QrCode, QrCodeEcc};

use super::library::MusicLibrary;
use super::player::{DesktopPlayer, MixFilter, PlayerRepeat};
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
    library: Arc<Library>,
    events: Events,
}

impl SyncServer {
    /// `name` is what phones show for this computer. Songs from phones go to `phone_folder`, or
    /// without one to a folder inside the first folder of the library.
    pub fn start(
        library: &MusicLibrary,
        data_dir: String,
        name: String,
        phone_folder: Option<String>,
    ) -> Result<SyncServer> {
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
        server.set_upload_folder(phone_folder.map(PathBuf::from));
        Ok(Self { server: Mutex::new(Some(server)), library: library.library.clone(), events })
    }

    /// Where songs from phones go. Null if there is no folder, or its drive is not connected.
    pub fn phone_folder(&self) -> Result<Option<String>> {
        let folder = self.with(Server::upload_folder)??;
        Ok(folder.map(|folder| folder.to_string_lossy().into_owned()))
    }

    /// Picks the folder for songs from phones, and adds it to the library if it is not part of it.
    pub fn set_phone_folder(&self, path: String) -> Result<()> {
        let folder = PathBuf::from(path);
        if !self.library.folders()?.iter().any(|f| folder.starts_with(f)) {
            self.library.add_folder(&folder)?;
        }
        self.with(|server| server.set_upload_folder(Some(folder)))
    }

    /// Lets paired phones control `player`.
    pub fn share_player(&self, player: &DesktopPlayer) -> Result<()> {
        self.with(|server| server.share_player(player.stage.clone()))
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
    /// The computer has no folder for songs from phones, or its drive is not connected.
    NoFolder,
    /// The disk of the computer is full.
    ComputerFull,
    /// The app on the computer has to be updated first.
    ComputerTooOld,
    Other,
}

pub struct SyncProblem {
    pub kind: ProblemKind,
    /// Technical, in English.
    pub text: String,
}

/// How far a transfer is, in either direction.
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
    /// The same for songs that are copied to the computer.
    pub upload: Option<DownloadState>,
    pub upload_problem: Option<SyncProblem>,
    pub downloaded: u32,
    pub downloaded_bytes: i64,
    pub not_downloaded: u32,
    pub not_downloaded_bytes: i64,
    pub waiting: u32,
    /// The user's own songs that are not on the computer.
    pub only_here: u32,
    pub only_here_bytes: i64,
    /// Goes up when lists have to be read again.
    pub list_version: i64,
    /// Goes up when lists are the same, but the state of some tracks is not.
    pub track_version: i64,
}

pub enum ComputerLink {
    /// No computer, or nobody needs it.
    Off,
    /// The computer is not in reach. The phone keeps trying.
    Searching,
    Connected,
    /// The app on the computer has to be updated first.
    TooOld,
}

/// The player on the computer, as the phone shows it.
pub struct ComputerPlayer {
    pub playing: bool,
    /// Whether the position moves. It does not while a song that plays is still loading.
    pub moving: bool,
    pub position_ms: i64,
    /// Missing when the queue is empty.
    pub song: Option<ComputerSong>,
    /// 0 to 100.
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: PlayerRepeat,
}

pub struct ComputerSong {
    /// Id in the library of this phone, if it is in there.
    pub track_id: Option<i64>,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub duration_ms: i64,
}

/// What comes after the current song of the computer.
pub struct ComputerQueue {
    /// The next ones. There can be more behind them.
    pub items: Vec<ComputerQueueItem>,
    pub more: u32,
    /// How many of `items` are the user's own. The ones behind them are from autoplay.
    pub own: u32,
    /// What the queue was started from. Can be empty.
    pub source: String,
    /// It was started from the single song that `source` names.
    pub mix: bool,
    pub filter: MixFilter,
    /// The genre or folder that [`MixFilter::Similar`] stands for. Empty if not known.
    pub topic: String,
}

pub struct ComputerQueueItem {
    pub item: i64,
    /// Id in the library of this phone, if it is in there.
    pub track_id: Option<i64>,
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
}

/// The phone as the remote control of the computer.
pub struct ComputerState {
    pub link: ComputerLink,
    /// Taps on songs play on the computer, and not here.
    pub picked: bool,
    /// The controls on this phone are for the computer: it is picked, and it is there or was a
    /// moment ago.
    pub active: bool,
    pub player: Option<ComputerPlayer>,
    /// Changes with [`PhoneSync::computer_queue`]. 0 if there is none.
    pub queue_version: i64,
    /// Something for the user to read. The number is another one each time.
    pub notice: Option<String>,
    pub notice_number: i64,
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
                #[cfg(target_os = "android")]
                crate::android::follow(&phone, &library.library);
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

    /// The computer's player. Sends the state now and after every change.
    pub fn computer_updates(&self, updates: StreamSink<ComputerState>) {
        let library = self.library.clone();
        self.phone.remote().listen(move |state| updates.add(computer_state(&library, state)).is_ok());
    }

    /// Plays songs of this phone's list on the computer, wherever they are, and picks it.
    /// `moved_at_ms` is the position if this phone was already playing them.
    /// `source` is what they are from, such as the name of an album. With `mix` it is a single song,
    /// and the computer goes on with songs like it.
    pub fn start_on_computer(
        &self,
        ids: Vec<i64>,
        index: u32,
        moved_at_ms: Option<i64>,
        source: String,
        mix: bool,
    ) -> Result<()> {
        let moved_at = moved_at_ms.map(|ms| Duration::from_millis(ms.max(0) as u64));
        self.remote(|remote| remote.start(&ids, index as usize, moved_at, source, mix))
    }

    pub fn play_next_on_computer(&self, ids: Vec<i64>) -> Result<()> {
        self.remote(|remote| remote.play_next(&ids))
    }

    pub fn enqueue_on_computer(&self, ids: Vec<i64>) -> Result<()> {
        self.remote(|remote| remote.enqueue(&ids))
    }

    /// Chooses whether taps on songs play on the computer or here.
    #[frb(sync)]
    pub fn pick_computer(&self, computer: bool) {
        self.phone.remote().pick(if computer { Output::Computer } else { Output::Here });
    }

    /// Whether the app is on screen. The phone looks for the computer only then, or while it
    /// controls music.
    #[frb(sync)]
    pub fn set_visible(&self, visible: bool) {
        self.phone.remote().set_visible(visible);
    }

    /// Whether this phone itself makes sound.
    #[frb(sync)]
    pub fn set_playing_here(&self, playing: bool) {
        self.phone.remote().set_playing_here(playing);
    }

    #[frb(sync)]
    pub fn computer_toggle(&self) -> Result<()> {
        self.remote(|remote| remote.toggle())
    }

    #[frb(sync)]
    pub fn computer_next(&self) -> Result<()> {
        self.remote(|remote| remote.next())
    }

    #[frb(sync)]
    pub fn computer_previous(&self) -> Result<()> {
        self.remote(|remote| remote.previous())
    }

    #[frb(sync)]
    pub fn computer_seek(&self, position_ms: i64) -> Result<()> {
        self.remote(|remote| remote.seek(Duration::from_millis(position_ms.max(0) as u64)))
    }

    /// 0 to 100.
    #[frb(sync)]
    pub fn computer_volume(&self, volume: f64) -> Result<()> {
        self.remote(|remote| remote.send(Command::SetVolume { volume }))
    }

    #[frb(sync)]
    pub fn computer_shuffle(&self, shuffle: bool) -> Result<()> {
        self.remote(|remote| remote.send(Command::SetShuffle { shuffle }))
    }

    #[frb(sync)]
    pub fn computer_repeat(&self, repeat: PlayerRepeat) -> Result<()> {
        let repeat = match repeat {
            PlayerRepeat::Off => control::Repeat::Off,
            PlayerRepeat::All => control::Repeat::All,
            PlayerRepeat::One => control::Repeat::One,
        };
        self.remote(|remote| remote.send(Command::SetRepeat { repeat }))
    }

    /// Null if the app on the computer is too old to say.
    #[frb(sync)]
    pub fn computer_queue(&self) -> Option<ComputerQueue> {
        let queue = self.phone.remote().state().queue?;
        let view = &queue.view;
        let items = view.items.iter().zip(&queue.tracks).map(|(item, track)| ComputerQueueItem {
            item: item.item,
            track_id: *track,
            title: item.song.title.clone(),
            artist: item.song.artist.clone(),
            duration_ms: item.song.duration_ms,
        });
        Some(ComputerQueue {
            items: items.collect(),
            more: view.more as u32,
            own: view.own as u32,
            source: view.source.clone(),
            mix: view.mix,
            filter: match view.filter {
                control::MixFilter::All => MixFilter::All,
                control::MixFilter::Favourites => MixFilter::Favourites,
                control::MixFilter::RarelyPlayed => MixFilter::RarelyPlayed,
                control::MixFilter::Similar => MixFilter::Similar,
            },
            topic: view.topic.clone(),
        })
    }

    #[frb(sync)]
    pub fn computer_jump_to(&self, item: i64) -> Result<()> {
        self.remote(|remote| remote.send(Command::JumpTo { item }))
    }

    #[frb(sync)]
    pub fn computer_remove(&self, item: i64) -> Result<()> {
        self.remote(|remote| remote.send(Command::Remove { item }))
    }

    /// Puts an item behind another one, or right behind the current song if there is none.
    #[frb(sync)]
    pub fn computer_move(&self, item: i64, after: Option<i64>) -> Result<()> {
        self.remote(|remote| {
            let current = remote.state().status.and_then(|status| status.item);
            match after.or(current) {
                Some(after) => remote.send(Command::Move { item, after }),
                None => Ok(()),
            }
        })
    }

    /// Lets autoplay on the computer pick again.
    #[frb(sync)]
    pub fn computer_mix_filter(&self, filter: MixFilter) -> Result<()> {
        let filter = match filter {
            MixFilter::All => control::MixFilter::All,
            MixFilter::Favourites => control::MixFilter::Favourites,
            MixFilter::RarelyPlayed => control::MixFilter::RarelyPlayed,
            MixFilter::Similar => control::MixFilter::Similar,
        };
        self.remote(|remote| remote.send(Command::SetMixFilter { filter }))
    }

    fn remote(&self, action: impl FnOnce(&control::Remote) -> music_sync::Result<()>) -> Result<()> {
        action(self.phone.remote()).map_err(|e| match e {
            Error::Unreachable => anyhow!("Your computer cannot be reached"),
            e => e.into(),
        })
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

    /// Copies the user's own songs to the computer. Those that it already has are left alone.
    pub fn copy_to_computer(&self, ids: Vec<i64>) -> Result<()> {
        Ok(self.phone.upload(&ids)?)
    }

    pub fn copy_all_to_computer(&self) -> Result<()> {
        Ok(self.phone.upload_all()?)
    }

    /// Those that were copied already stay on the computer.
    pub fn do_not_copy(&self, ids: Vec<i64>) -> Result<()> {
        Ok(self.phone.remove_uploads(&ids)?)
    }

    pub fn cancel_copying(&self) -> Result<()> {
        Ok(self.phone.cancel_uploads()?)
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

/// The cover of a track in its full size, from the paired computer if the song is not on this device.
pub(crate) fn picture(library: &Arc<Library>, track: i64) -> Result<Option<Vec<u8>>> {
    let current = lock(&PHONE);
    let phone = current.as_ref().filter(|(_, phone)| phone.uses(library)).map(|(_, phone)| phone.clone());
    drop(current);
    match phone {
        Some(phone) => Ok(phone.picture(track)?),
        None => Ok(library.picture(track)?),
    }
}

fn computer_state(library: &Library, state: RemoteState) -> ComputerState {
    let track = state.track;
    let (notice_number, notice) = state.notice.map_or((0, None), |(n, text)| (n as i64, Some(text)));
    ComputerState {
        link: match state.connection {
            Connection::Off => ComputerLink::Off,
            Connection::Searching => ComputerLink::Searching,
            Connection::Connected => ComputerLink::Connected,
            Connection::TooOld => ComputerLink::TooOld,
        },
        picked: state.output == Output::Computer,
        active: state.active,
        queue_version: state.queue.map_or(0, |queue| queue.version),
        player: state.status.map(|status| ComputerPlayer {
            playing: status.playing,
            moving: status.moving,
            position_ms: status.position_ms,
            song: status.song.map(|song| ComputerSong {
                track_id: track,
                title: song.title,
                artist: song.artist,
                cover: track.and_then(|track| cover_of(library, track)),
                duration_ms: song.duration_ms,
            }),
            volume: status.volume,
            muted: status.muted,
            shuffle: status.shuffle,
            repeat: match status.repeat {
                control::Repeat::Off => PlayerRepeat::Off,
                control::Repeat::All => PlayerRepeat::All,
                control::Repeat::One => PlayerRepeat::One,
            },
        }),
        notice,
        notice_number,
    }
}

/// Path of the cover of a track, if it is there.
pub(crate) fn cover_of(library: &Library, track: i64) -> Option<String> {
    let key = library.tracks(&[track]).ok()?.pop()?.art_key?;
    let path = library.cover_path(&key);
    path.exists().then(|| path.to_string_lossy().into_owned())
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
            Problem::NoFolder => {
                SyncProblem { kind: ProblemKind::NoFolder, text: Error::NoFolder.to_string() }
            }
            Problem::DesktopFull => {
                SyncProblem { kind: ProblemKind::ComputerFull, text: Error::DesktopFull.to_string() }
            }
            Problem::DesktopTooOld => {
                SyncProblem { kind: ProblemKind::ComputerTooOld, text: Error::DesktopTooOld.to_string() }
            }
            Problem::Other(text) => SyncProblem { kind: ProblemKind::Other, text },
        })
    };
    let transfer = |progress: Option<DownloadProgress>| {
        progress.map(|d| DownloadState {
            tracks_done: d.tracks_done as u32,
            tracks_total: d.tracks_total as u32,
            bytes_done: d.bytes_done as i64,
            bytes_total: d.bytes_total as i64,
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
        download: transfer(status.download),
        download_problem: problem(status.download_problem),
        upload: transfer(status.upload),
        upload_problem: problem(status.upload_problem),
        downloaded: status.offline.downloaded as u32,
        downloaded_bytes: status.offline.downloaded_bytes,
        not_downloaded: status.offline.not_downloaded as u32,
        not_downloaded_bytes: status.offline.not_downloaded_bytes,
        waiting: status.offline.waiting as u32,
        only_here: status.offline.only_here as u32,
        only_here_bytes: status.offline.only_here_bytes,
        list_version: status.list_version as i64,
        track_version: status.track_version as i64,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
