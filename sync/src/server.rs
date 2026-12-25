//! The desktop side: answers paired phones on the local network.

use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use music_core::{CatalogChanges, Library, Lyrics, Sound, SyncSide, UserChanges, version_on_disk};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::sync::Semaphore;
use tokio_io_timeout::TimeoutStream;
use tokio_util::io::ReaderStream;

use crate::control::{PART_BODY, PROTOCOL, Stage, serve_link};
use crate::discovery::Announcement;
use crate::pairing::Invitation;
use crate::range::{self, Part};
use crate::receive::{self, Inbox};
use crate::state::{decode, encode, load, random_text, save};
use crate::tls::{self, Fingerprint};
use crate::{DEFAULT_PORT, Error, Result};

const PAIRING_LIFETIME: Duration = Duration::from_secs(5 * 60);
const CATALOG_PAGE: usize = 2000;
const MAX_CONNECTIONS: usize = 64;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Also how long a connection may sit unused between two requests.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// A phone that left the network stops reading. So does a paused player, which reconnects.
const STALLED_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const READ_BUFFER: usize = 256 * 1024;
const SMALL_BODY: usize = 16 * 1024;
const USER_CHANGES_BODY: usize = 64 * 1024 * 1024;

/// A paired phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Unix time in seconds.
    pub paired_at: u64,
    /// The token itself is only on the phone.
    token_hash: String,
}

/// Something a phone did. Sent from a background thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerEvent {
    /// A phone used the pairing code, which is now void.
    Paired(Device),
    /// A phone ended its pairing.
    Unpaired,
    /// A phone brought changes to playlists, ratings or plays.
    LibraryChanged,
}

/// Show this as a QR code.
#[derive(Debug, Clone)]
pub struct PairingCode {
    pub text: String,
    pub expires_in: Duration,
}

/// What survives a restart.
#[derive(Serialize, Deserialize)]
struct Saved {
    certificate: String,
    key: String,
    devices: Vec<Device>,
}

pub struct Shared {
    pub library: Arc<Library>,
    pub inbox: Inbox,
    name: String,
    file: PathBuf,
    saved: Mutex<Saved>,
    invitation: Mutex<Option<(String, Instant)>>,
    on_event: Box<dyn Fn(ServerEvent) + Send + Sync>,
    /// The player that phones can control.
    stage: OnceLock<Arc<Stage>>,
}

/// Runs until dropped.
pub struct Server {
    shared: Arc<Shared>,
    fingerprint: Fingerprint,
    port: u16,
    announcement: Option<Announcement>,
    runtime: Option<Runtime>,
}

impl Server {
    /// Starts listening. `dir` keeps the certificate and the paired phones. `name` is what
    /// phones show for this computer.
    pub fn start(
        library: Arc<Library>,
        dir: &Path,
        name: &str,
        on_event: impl Fn(ServerEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let file = dir.join("server.json");
        let saved = match load::<Saved>(&file)? {
            Some(saved) => saved,
            None => {
                let (certificate, key) = tls::new_identity()?;
                let saved =
                    Saved { certificate: encode(&certificate), key: encode(&key), devices: Vec::new() };
                save(&file, &saved)?;
                saved
            }
        };
        let damaged = || Error::Certificate("server.json is damaged".into());
        let certificate = decode(&saved.certificate).ok_or_else(damaged)?;
        let acceptor = tls::acceptor(&certificate, &decode(&saved.key).ok_or_else(damaged)?)?;
        let fingerprint = tls::fingerprint(&certificate);

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("sync-server")
            .enable_all()
            .build()?;
        let listener = runtime.block_on(async {
            match TcpListener::bind((Ipv4Addr::UNSPECIFIED, DEFAULT_PORT)).await {
                Ok(listener) => Ok(listener),
                Err(_) => TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await,
            }
        })?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            library,
            inbox: Inbox::new(dir.join("uploads"))?,
            name: name.to_owned(),
            file,
            saved: Mutex::new(saved),
            invitation: Mutex::new(None),
            on_event: Box::new(on_event),
            stage: OnceLock::new(),
        });
        runtime.spawn(accept(listener, acceptor, router(shared.clone())));
        let announcement = Announcement::start(&fingerprint, port);
        Ok(Self { shared, fingerprint, port, announcement, runtime: Some(runtime) })
    }

    /// Lets phones control a player. Until then they only sync.
    pub fn share_player(&self, stage: Arc<Stage>) {
        let _ = self.shared.stage.set(stage);
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Lets one phone pair. Replaces an earlier code that is still open.
    pub fn new_pairing_code(&self) -> Result<PairingCode> {
        let secret = random_text::<16>();
        let invitation = Invitation {
            addresses: local_addresses()?.into_iter().map(|ip| SocketAddrV4::new(ip, self.port)).collect(),
            secret: secret.clone(),
            fingerprint: self.fingerprint,
        };
        *lock(&self.shared.invitation) = Some((secret, Instant::now() + PAIRING_LIFETIME));
        Ok(PairingCode { text: invitation.to_text(), expires_in: PAIRING_LIFETIME })
    }

    /// Call this when the QR code is closed.
    pub fn cancel_pairing(&self) {
        *lock(&self.shared.invitation) = None;
    }

    pub fn devices(&self) -> Vec<Device> {
        lock(&self.shared.saved).devices.clone()
    }

    /// Where songs from phones go. It must be in one of the library's folders. Without one, it is a
    /// folder inside the first of them.
    pub fn set_upload_folder(&self, folder: Option<PathBuf>) {
        self.shared.inbox.set_folder(folder);
    }

    /// Where songs from phones go now. `None` if there is no such folder, or its drive is not
    /// connected. Phones are told so.
    pub fn upload_folder(&self) -> Result<Option<PathBuf>> {
        Ok(self.shared.inbox.folder(&self.shared.library)?)
    }

    /// The phone is refused from its next request on.
    pub fn remove_device(&self, id: &str) -> Result<()> {
        self.shared.change_devices(|devices| devices.retain(|d| d.id != id))?;
        if let Some(stage) = self.shared.stage.get() {
            stage.disconnect(id);
        }
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.announcement.take());
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Shared {
    fn change_devices(&self, change: impl FnOnce(&mut Vec<Device>)) -> Result<()> {
        let mut saved = lock(&self.saved);
        let before = saved.devices.clone();
        change(&mut saved.devices);
        let result = save(&self.file, &*saved);
        if result.is_err() {
            saved.devices = before;
        }
        result
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(_) => false,
    }
}

/// Addresses that a phone on the same network might reach. Loopback only when there is no other,
/// which lets two programs on one computer pair.
fn local_addresses() -> Result<Vec<Ipv4Addr>> {
    let mut found: Vec<Ipv4Addr> = if_addrs::get_if_addrs()?
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if is_local(ip.into()) => Some(ip),
            _ => None,
        })
        .collect();
    // Home routers mostly use 192.168. Virtual network adapters mostly use the others.
    found.sort_by_key(|ip| (ip.is_loopback(), ip.is_link_local(), ip.octets()[0] != 192));
    found.dedup();
    if found.iter().any(|ip| !ip.is_loopback()) {
        found.retain(|ip| !ip.is_loopback());
    }
    // More would make the QR code hard to scan.
    found.truncate(6);
    Ok(found)
}

async fn accept(listener: TcpListener, acceptor: tokio_rustls::TlsAcceptor, router: Router) {
    let free = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (tcp, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(_) => {
                // Out of file handles, most likely. Trying again at once would spin.
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        if !is_local(peer.ip()) {
            continue;
        }
        let Ok(permit) = free.clone().try_acquire_owned() else { continue };
        let (acceptor, router) = (acceptor.clone(), router.clone());
        tokio::spawn(async move {
            serve(tcp, acceptor, router).await;
            drop(permit);
        });
    }
}

async fn serve(tcp: TcpStream, acceptor: tokio_rustls::TlsAcceptor, router: Router) {
    let _ = tcp.set_nodelay(true);
    let mut tcp = TimeoutStream::new(tcp);
    tcp.set_write_timeout(Some(STALLED_TIMEOUT));
    let handshake = tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(Box::pin(tcp)));
    let Ok(Ok(tls)) = handshake.await else { return };
    let _ = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(IDLE_TIMEOUT)
        .serve_connection(TokioIo::new(tls), TowerToHyperService::new(router))
        .with_upgrades()
        .await;
}

fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/v1/pairing", delete(unpair))
        .route("/v1/catalog", get(catalog))
        .route("/v1/user-changes", post(user_changes).layer(DefaultBodyLimit::max(USER_CHANGES_BODY)))
        .route("/v1/tracks/{id}/file", get(track_file))
        .route("/v1/tracks/{id}/hash", get(track_hash))
        .route("/v1/tracks/{id}/sound", get(track_sound))
        .route("/v1/tracks/{id}/lyrics", get(track_lyrics))
        .route("/v1/tracks/{id}/picture", get(track_picture))
        .route("/v1/covers/{key}", get(cover))
        .route("/v1/control", get(control))
        .route("/v1/parts/{request}", post(song_part).layer(DefaultBodyLimit::max(PART_BODY)))
        .route("/v1/uploads", post(receive::offer))
        .route("/v1/uploads/{id}", put(receive::piece))
        .route("/v1/uploads/{id}/finish", post(receive::finish))
        .route_layer(axum::middleware::from_fn_with_state(shared.clone(), authorize))
        .route("/v1/pair", post(pair))
        .layer(DefaultBodyLimit::max(SMALL_BODY))
        .with_state(shared)
}

pub type Answer<T> = std::result::Result<T, StatusCode>;

/// Runs database and file work where it cannot hold up other connections.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Answer<T> {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(value)) => Ok(value),
        _ => Err(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

#[derive(Clone)]
struct DeviceId(String);

async fn authorize(State(shared): State<Arc<Shared>>, mut request: Request, next: Next) -> Answer<Response> {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    // Comparing hashes gives nothing away through timing.
    let hash = hash_text(token);
    let id = lock(&shared.saved).devices.iter().find(|d| d.token_hash == hash).map(|d| d.id.clone());
    request.extensions_mut().insert(DeviceId(id.ok_or(StatusCode::UNAUTHORIZED)?));
    Ok(next.run(request).await)
}

fn hash_text(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

#[derive(Serialize, Deserialize)]
pub struct PairRequest {
    pub secret: String,
    pub device_id: String,
    pub device_name: String,
}

#[derive(Serialize, Deserialize)]
pub struct PairAnswer {
    pub server_name: String,
    pub token: String,
}

async fn pair(
    State(shared): State<Arc<Shared>>,
    Json(request): Json<PairRequest>,
) -> Answer<Json<PairAnswer>> {
    {
        let mut invitation = lock(&shared.invitation);
        let valid = invitation.as_ref().is_some_and(|(secret, expires)| {
            Instant::now() < *expires
                && blake3::hash(secret.as_bytes()) == blake3::hash(request.secret.as_bytes())
        });
        if !valid {
            return Err(StatusCode::FORBIDDEN);
        }
        *invitation = None;
    }
    let token = random_text::<32>();
    let device = Device {
        id: request.device_id,
        name: request.device_name.chars().filter(|c| !c.is_control()).take(100).collect(),
        paired_at: std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs()),
        token_hash: hash_text(&token),
    };
    let server_name = shared.name.clone();
    blocking(move || {
        shared.change_devices(|devices| {
            devices.retain(|d| d.id != device.id);
            devices.push(device.clone());
        })?;
        (shared.on_event)(ServerEvent::Paired(device));
        Ok(())
    })
    .await?;
    Ok(Json(PairAnswer { server_name, token }))
}

async fn unpair(State(shared): State<Arc<Shared>>, Extension(device): Extension<DeviceId>) -> Answer<()> {
    blocking(move || {
        shared.change_devices(|devices| devices.retain(|d| d.id != device.0))?;
        (shared.on_event)(ServerEvent::Unpaired);
        Ok(())
    })
    .await
}

#[derive(Deserialize)]
struct CatalogQuery {
    #[serde(default)]
    library: String,
    #[serde(default)]
    cursor: i64,
}

async fn catalog(
    State(shared): State<Arc<Shared>>,
    Query(query): Query<CatalogQuery>,
) -> Answer<Json<CatalogChanges>> {
    blocking(move || Ok(shared.library.catalog_since(&query.library, query.cursor, CATALOG_PAGE)?))
        .await
        .map(Json)
}

/// Both directions of the exchange of playlists, ratings and plays.
#[derive(Serialize, Deserialize)]
pub struct Exchange {
    /// In a request, up to where the phone has read. In an answer, the value for next time.
    pub cursor: i64,
    pub changes: UserChanges,
}

async fn user_changes(
    State(shared): State<Arc<Shared>>,
    Json(theirs): Json<Exchange>,
) -> Answer<Json<Exchange>> {
    blocking(move || {
        shared.library.merge_user_changes(SyncSide::Desktop, &theirs.changes)?;
        if !theirs.changes.is_empty() {
            (shared.on_event)(ServerEvent::LibraryChanged);
        }
        let (changes, cursor) = shared.library.user_changes_since(SyncSide::Desktop, theirs.cursor)?;
        Ok(Exchange { cursor, changes })
    })
    .await
    .map(Json)
}

/// Opens a track and returns it with its path, size and version.
async fn open_track(shared: Arc<Shared>, id: i64) -> Answer<(tokio::fs::File, String, u64, String)> {
    let path = blocking(move || Ok(shared.library.own_file(id)?)).await?.ok_or(StatusCode::NOT_FOUND)?;
    let unavailable = |_| StatusCode::SERVICE_UNAVAILABLE;
    let file = tokio::fs::File::open(&path).await.map_err(unavailable)?;
    // Of the open file and not of the path, which may point to another file by now.
    let meta = file.metadata().await.map_err(unavailable)?;
    Ok((file, path, meta.len(), version_on_disk(&meta)))
}

async fn track_file(
    State(shared): State<Arc<Shared>>,
    UrlPath(id): UrlPath<i64>,
    headers: HeaderMap,
) -> Answer<Response> {
    let (file, path, size, version) = open_track(shared, id).await?;
    file_answer(file, &path, size, &version, &headers).await
}

/// Answers with the part of the file that `headers` ask for.
pub async fn file_answer(
    mut file: tokio::fs::File,
    path: &str,
    size: u64,
    version: &str,
    headers: &HeaderMap,
) -> Answer<Response> {
    let etag = format!("\"{version}\"");
    let text = |name| headers.get(name).and_then(|v| v.to_str().ok());
    let same_file = text(header::IF_RANGE).is_none_or(|wanted| wanted == etag);
    let part = if same_file { range::parse(text(header::RANGE), size) } else { Part::Whole };
    let answer = Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, etag)
        .header(header::CONTENT_TYPE, content_type(path));
    let (answer, first, end) = match part {
        Part::Whole => (answer, 0, size),
        Part::Range(first, end) => {
            let range = format!("bytes {first}-{}/{size}", end - 1);
            (answer.status(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, range), first, end)
        }
        Part::Unsatisfiable => {
            let answer = answer
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"));
            return answer.body(Body::empty()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    if first > 0 {
        let sought = file.seek(std::io::SeekFrom::Start(first)).await;
        sought.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    }
    answer
        .header(header::CONTENT_LENGTH, end - first)
        .body(Body::from_stream(ReaderStream::with_capacity(file.take(end - first), READ_BUFFER)))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[derive(Serialize, Deserialize)]
pub struct TrackHash {
    pub version: String,
    pub blake3: String,
}

async fn track_hash(State(shared): State<Arc<Shared>>, UrlPath(id): UrlPath<i64>) -> Answer<Json<TrackHash>> {
    let (file, _, _, version) = open_track(shared, id).await?;
    let file = file.into_std().await;
    let hash = tokio::task::spawn_blocking(move || {
        let mut hasher = blake3::Hasher::new();
        hasher.update_reader(file).map(|h| h.finalize().to_hex().to_string())
    });
    let blake3 = hash
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(Json(TrackHash { version, blake3 }))
}

async fn track_sound(State(shared): State<Arc<Shared>>, UrlPath(id): UrlPath<i64>) -> Answer<Json<Sound>> {
    let sound = about_file(shared, id, Library::own_sound).await?;
    sound.map(Json).ok_or(StatusCode::SERVICE_UNAVAILABLE)
}

#[derive(Serialize, Deserialize)]
pub struct TrackLyrics {
    /// `None` when the track has none.
    pub lyrics: Option<Lyrics>,
}

async fn track_lyrics(
    State(shared): State<Arc<Shared>>,
    UrlPath(id): UrlPath<i64>,
) -> Answer<Json<TrackLyrics>> {
    let lyrics = about_file(shared, id, Library::lyrics).await?;
    Ok(Json(TrackLyrics { lyrics }))
}

/// The cover in its full size, as it is in the song or next to it.
async fn track_picture(State(shared): State<Arc<Shared>>, UrlPath(id): UrlPath<i64>) -> Answer<Vec<u8>> {
    let picture = about_file(shared, id, Library::picture).await?;
    picture.ok_or(StatusCode::NOT_FOUND)
}

/// Asks the library something that it has to read the file of a track for.
async fn about_file<T: Send + 'static>(
    shared: Arc<Shared>,
    id: i64,
    ask: fn(&Library, i64) -> music_core::Result<T>,
) -> Answer<T> {
    let answer = blocking(move || {
        let known = shared.library.own_file(id)?.is_some();
        Ok(known.then(|| ask(&shared.library, id)))
    });
    answer.await?.ok_or(StatusCode::NOT_FOUND)?.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

/// Turns the connection into the one for playback control.
async fn control(
    State(shared): State<Arc<Shared>>,
    Extension(device): Extension<DeviceId>,
    mut request: Request,
) -> Answer<Response> {
    let stage = shared.stage.get().ok_or(StatusCode::SERVICE_UNAVAILABLE)?.clone();
    if request.headers().get(header::UPGRADE).is_none_or(|protocol| protocol != PROTOCOL) {
        return Err(StatusCode::UPGRADE_REQUIRED);
    }
    let upgrade = hyper::upgrade::on(&mut request);
    tokio::spawn(async move {
        if let Ok(stream) = upgrade.await {
            serve_link(stage, device.0, TokioIo::new(stream)).await;
        }
    });
    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::CONNECTION, "upgrade")
        .header(header::UPGRADE, PROTOCOL)
        .body(Body::empty())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[derive(Deserialize)]
struct PartQuery {
    offset: u64,
    size: u64,
}

#[derive(Serialize)]
struct PartAnswer {
    /// Where the phone should go on. `None` ends it.
    next: Option<u64>,
}

/// A piece of a song that only the phone has.
async fn song_part(
    State(shared): State<Arc<Shared>>,
    UrlPath(request): UrlPath<u64>,
    Query(part): Query<PartQuery>,
    bytes: bytes::Bytes,
) -> Answer<Json<PartAnswer>> {
    let stage = shared.stage.get().ok_or(StatusCode::NOT_FOUND)?.clone();
    blocking(move || Ok(stage.part(request, part.offset, part.size, &bytes)?))
        .await
        .map(|next| Json(PartAnswer { next }))
}

async fn cover(State(shared): State<Arc<Shared>>, UrlPath(key): UrlPath<String>) -> Answer<Response> {
    // The key becomes part of a path.
    if !is_cover_key(&key) {
        return Err(StatusCode::NOT_FOUND);
    }
    let jpeg = tokio::fs::read(shared.library.cover_path(&key)).await.map_err(|_| StatusCode::NOT_FOUND)?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], jpeg).into_response())
}

pub fn is_cover_key(key: &str) -> bool {
    (3..=64).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// iOS will not play a file without a proper type.
fn content_type(path: &str) -> &'static str {
    let extension = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or_default();
    match extension.to_ascii_lowercase().as_str() {
        "mp3" => "audio/mpeg",
        "m4a" | "m4b" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_local_network_is_served() {
        for ip in ["192.168.1.5", "10.1.2.3", "172.16.0.1", "169.254.3.4", "127.0.0.1"] {
            assert!(is_local(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "100.64.0.1", "192.169.0.1", "2001:db8::1", "::1"] {
            assert!(!is_local(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn cover_keys_cannot_leave_the_folder() {
        assert!(is_cover_key("0123456789abcdef"));
        for key in ["", "ab", "../../x", "ab/cd", "ab.cd", "ab\\cd"] {
            assert!(!is_cover_key(key), "{key}");
        }
    }
}
