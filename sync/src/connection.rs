//! The phone's connections to its desktop.

use std::net::SocketAddrV4;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::client::conn::http1::{SendRequest, handshake};
use hyper::header::{AUTHORIZATION, CONNECTION, CONTENT_TYPE, HOST, HeaderName, UPGRADE};
use hyper::upgrade::Upgraded;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio::sync::mpsc::unbounded_channel;
use tokio_rustls::TlsConnector;

use crate::state::{decode, save};
use crate::tls::{self, Fingerprint};
use crate::{Error, Result, discovery};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Known addresses usually answer long before this.
const DISCOVERY_DELAY: Duration = Duration::from_millis(700);
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(4);
/// Long, because the desktop may first have to hash a big file on a slow disk.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
/// A computer that went to sleep does not close its connections, and a request on such a one hangs.
/// A new connection takes a few milliseconds, so an old one is not worth the risk.
const REUSE_WITHIN: Duration = Duration::from_secs(15);
const MAX_ANSWER: usize = 256 * 1024 * 1024;

/// What the phone remembers about its desktop.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pairing {
    pub server_name: String,
    fingerprint: String,
    token: String,
    /// The one that worked last comes first.
    addresses: Vec<SocketAddrV4>,
}

impl Pairing {
    pub fn new(fingerprint: &Fingerprint, addresses: Vec<SocketAddrV4>) -> Self {
        Self {
            server_name: String::new(),
            fingerprint: crate::state::encode(fingerprint),
            token: String::new(),
            addresses,
        }
    }

    pub fn accepted(mut self, server_name: String, token: String) -> Self {
        (self.server_name, self.token) = (server_name, token);
        self
    }
}

type Connection = SendRequest<Full<Bytes>>;

pub struct Desktop {
    file: PathBuf,
    fingerprint: Fingerprint,
    tls: TlsConnector,
    pairing: Mutex<Pairing>,
    idle: Mutex<Vec<(Connection, Instant)>>,
}

impl Desktop {
    /// `file` is where the pairing is stored. It is only written after pairing succeeded.
    pub fn new(file: PathBuf, pairing: Pairing) -> Result<Self> {
        let fingerprint = decode(&pairing.fingerprint)
            .and_then(|f| f.try_into().ok())
            .ok_or_else(|| Error::Certificate("pairing.json is damaged".into()))?;
        Ok(Self {
            file,
            fingerprint,
            tls: tls::connector(fingerprint)?,
            pairing: Mutex::new(pairing),
            idle: Mutex::default(),
        })
    }

    pub fn pairing(&self) -> Pairing {
        lock(&self.pairing).clone()
    }

    pub fn set_addresses(&self, addresses: Vec<SocketAddrV4>) -> Result<()> {
        let mut pairing = lock(&self.pairing);
        pairing.addresses = addresses;
        save(&self.file, &*pairing)
    }

    pub async fn get(&self, path: &str, headers: &[(HeaderName, &str)]) -> Result<Response<Incoming>> {
        self.send(Method::GET, path, headers, Bytes::new()).await
    }

    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        json(self.get(path, &[]).await?).await
    }

    pub async fn post_json<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        let body = serde_json::to_vec(body).map_err(protocol)?;
        json(self.send(Method::POST, path, &[(CONTENT_TYPE, "application/json")], body.into()).await?).await
    }

    /// Answers other than success and "range not satisfiable" become errors.
    ///
    /// Every request may be sent twice, because a reused connection can turn out to be dead.
    /// Requests have to tolerate that.
    pub async fn send(
        &self,
        method: Method,
        path: &str,
        headers: &[(HeaderName, &str)],
        body: Bytes,
    ) -> Result<Response<Incoming>> {
        let request = || {
            let token = &lock(&self.pairing).token;
            let mut request = Request::builder().method(&method).uri(path).header(HOST, "music-app");
            if !token.is_empty() {
                request = request.header(AUTHORIZATION, format!("Bearer {token}"));
            }
            for (name, value) in headers {
                request = request.header(name, *value);
            }
            request.body(Full::new(body.clone())).map_err(protocol)
        };
        let mut answer = None;
        if let Some(mut connection) = self.take_idle() {
            answer = exchange(&mut connection, request()?).await.map(|a| (a, connection));
        }
        let (answer, connection) = match answer {
            Some(answered) => answered,
            None => {
                let mut connection = self.connect().await?;
                let answer = exchange(&mut connection, request()?).await.ok_or(Error::Unreachable)?;
                (answer, connection)
            }
        };
        // It only counts as ready again once this answer has been read to its end.
        lock(&self.idle).push((connection, Instant::now()));
        match answer.status() {
            status if status.is_success() => Ok(answer),
            StatusCode::RANGE_NOT_SATISFIABLE => Ok(answer),
            StatusCode::UNAUTHORIZED => Err(Error::NotPaired),
            StatusCode::FORBIDDEN => Err(Error::PairingRefused),
            StatusCode::NOT_FOUND => Err(Error::NotFound),
            StatusCode::SERVICE_UNAVAILABLE => Err(Error::Unavailable),
            StatusCode::CONFLICT => Err(Error::NoFolder),
            StatusCode::INSUFFICIENT_STORAGE => Err(Error::DesktopFull),
            StatusCode::UNSUPPORTED_MEDIA_TYPE => Err(Error::Refused),
            StatusCode::UNPROCESSABLE_ENTITY => Err(Error::Damaged),
            status => Err(protocol(status)),
        }
    }

    /// Opens the two-way connection of [`crate::control`]. Always a new one.
    pub async fn open_control(&self) -> Result<TokioIo<Upgraded>> {
        let mut connection = self.connect().await?;
        let token = lock(&self.pairing).token.clone();
        let request = Request::get("/v1/control")
            .header(HOST, "music-app")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header(CONNECTION, "upgrade")
            .header(UPGRADE, crate::control::PROTOCOL)
            .body(Full::default())
            .map_err(protocol)?;
        let answer = exchange(&mut connection, request).await.ok_or(Error::Unreachable)?;
        match answer.status() {
            StatusCode::SWITCHING_PROTOCOLS => {
                let upgraded = hyper::upgrade::on(answer).await.map_err(|_| Error::Unreachable)?;
                Ok(TokioIo::new(upgraded))
            }
            StatusCode::UNAUTHORIZED => Err(Error::NotPaired),
            StatusCode::NOT_FOUND => Err(Error::NotFound),
            StatusCode::SERVICE_UNAVAILABLE => Err(Error::Unavailable),
            status => Err(protocol(status)),
        }
    }

    fn take_idle(&self) -> Option<Connection> {
        let mut idle = lock(&self.idle);
        idle.retain(|(c, used)| !c.is_closed() && !(c.is_ready() && used.elapsed() > REUSE_WITHIN));
        let ready = idle.iter().position(|(c, _)| c.is_ready())?;
        Some(idle.swap_remove(ready).0)
    }

    /// Tries all known addresses at once, and looks for new ones if that takes long.
    async fn connect(&self) -> Result<Connection> {
        let known = lock(&self.pairing).addresses.clone();
        let (found, mut addresses) = unbounded_channel();
        for address in known {
            let _ = found.send(address);
        }
        let search = async {
            tokio::time::sleep(DISCOVERY_DELAY).await;
            discovery::find(&self.fingerprint, DISCOVERY_TIMEOUT, found).await;
        };
        let connect = async {
            let mut attempts = FuturesUnordered::new();
            loop {
                tokio::select! {
                    Some(address) = addresses.recv() => attempts.push(self.open(address)),
                    Some(opened) = attempts.next() => if opened.is_some() { return opened },
                    else => return None,
                }
            }
        };
        // `connect` ends by itself once the search is over and all attempts have failed.
        tokio::pin!(search, connect);
        let opened = tokio::select! {
            opened = &mut connect => opened,
            () = &mut search => connect.await,
        };
        let (address, connection) = opened.ok_or(Error::Unreachable)?;
        let mut pairing = lock(&self.pairing);
        if pairing.addresses.first() != Some(&address) {
            pairing.addresses.retain(|a| *a != address);
            pairing.addresses.insert(0, address);
            pairing.addresses.truncate(8);
            // Not stored before pairing succeeded. Failing to store it only costs time later.
            if !pairing.token.is_empty() {
                let _ = save(&self.file, &*pairing);
            }
        }
        Ok(connection)
    }

    async fn open(&self, address: SocketAddrV4) -> Option<(SocketAddrV4, Connection)> {
        let attempt = async {
            let tcp = TcpStream::connect(address).await.ok()?;
            let _ = tcp.set_nodelay(true);
            let tls = self.tls.connect(tls::server_name(), tcp).await.ok()?;
            handshake(TokioIo::new(tls)).await.ok()
        };
        let (sender, connection) = tokio::time::timeout(CONNECT_TIMEOUT, attempt).await.ok()??;
        tokio::spawn(connection.with_upgrades());
        Some((address, sender))
    }
}

async fn exchange(connection: &mut Connection, request: Request<Full<Bytes>>) -> Option<Response<Incoming>> {
    tokio::time::timeout(ANSWER_TIMEOUT, connection.send_request(request)).await.ok()?.ok()
}

/// Reads a whole small answer.
pub async fn read(answer: Response<Incoming>) -> Result<Bytes> {
    let body = Limited::new(answer.into_body(), MAX_ANSWER).collect();
    let body = tokio::time::timeout(ANSWER_TIMEOUT, body).await.map_err(|_| Error::Unreachable)?;
    Ok(body.map_err(|_| Error::Unreachable)?.to_bytes())
}

pub async fn json<T: DeserializeOwned>(answer: Response<Incoming>) -> Result<T> {
    serde_json::from_slice(&read(answer).await?).map_err(protocol)
}

pub fn protocol(e: impl std::fmt::Display) -> Error {
    Error::Protocol(e.to_string())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
