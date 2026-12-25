//! A tiny web server on the phone itself, so that any player can stream from the desktop.

use std::net::Ipv4Addr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use music_core::{Library, version_on_disk};
use tokio::net::TcpListener;

use crate::connection::Desktop;
use crate::server::file_answer;
use crate::state::random_text;
use crate::transfer::RemoteFile;
use crate::{Error, Result};

pub struct LocalServer {
    port: u16,
    /// Other apps on the phone can reach the port, but cannot guess this.
    token: String,
}

struct Shared {
    desktop: Arc<Desktop>,
    library: Arc<Library>,
    token: String,
}

impl LocalServer {
    pub async fn start(desktop: Arc<Desktop>, library: Arc<Library>) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let token = random_text::<16>();
        let shared = Arc::new(Shared { desktop, library, token: token.clone() });
        let router = Router::new().route("/{token}/{file}", get(stream)).with_state(shared);
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    continue;
                };
                let service = TowerToHyperService::new(router.clone());
                tokio::spawn(
                    hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(tcp), service),
                );
            }
        });
        Ok(Self { port, token })
    }

    pub fn url(&self, track: i64, extension: &str) -> String {
        format!("http://127.0.0.1:{}/{}/{track}.{extension}", self.port, self.token)
    }
}

async fn stream(
    State(shared): State<Arc<Shared>>,
    Path((token, file)): Path<(String, String)>,
    headers: HeaderMap,
) -> std::result::Result<Response, StatusCode> {
    if blake3::hash(token.as_bytes()) != blake3::hash(shared.token.as_bytes()) {
        return Err(StatusCode::NOT_FOUND);
    }
    let id: i64 = file.split('.').next().and_then(|id| id.parse().ok()).ok_or(StatusCode::NOT_FOUND)?;
    let library = shared.library.clone();
    let track = match tokio::task::spawn_blocking(move || library.remote_track(id)).await {
        Ok(Ok(track)) => track.ok_or(StatusCode::NOT_FOUND)?,
        _ => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };
    // A long queue keeps its URLs, while some of its songs may have been downloaded since.
    if let Some(path) = track.file
        && let Ok(file) = tokio::fs::File::open(&path).await
        && let Ok(meta) = file.metadata().await
    {
        let version = version_on_disk(&meta);
        return file_answer(file, &path.to_string_lossy(), meta.len(), &version, &headers).await;
    }
    let remote_id = track.remote_id.ok_or(StatusCode::NOT_FOUND)?;
    let text = |name| headers.get(name).and_then(|v| v.to_str().ok());
    let (range, if_range) = (text(header::RANGE), text(header::IF_RANGE));
    let remote = RemoteFile::open(shared.desktop.clone(), remote_id, range, if_range).await;
    let remote = remote.map_err(|e| match e {
        Error::NotFound => StatusCode::NOT_FOUND,
        Error::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::BAD_GATEWAY,
    })?;
    let mut answer = Response::builder().status(remote.status);
    let passed_on = [
        header::ACCEPT_RANGES,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::CONTENT_TYPE,
        header::ETAG,
    ];
    for name in passed_on {
        if let Some(value) = remote.headers.get(&name) {
            answer = answer.header(name, value);
        }
    }
    let body = futures_util::stream::try_unfold(remote, |mut remote| async move {
        Ok::<_, Error>(remote.next().await?.map(|data| (data, remote)))
    });
    answer.body(Body::from_stream(body)).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
