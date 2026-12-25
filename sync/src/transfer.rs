//! Reading files from the desktop, for downloads and for the player.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::header::{CONTENT_LENGTH, CONTENT_RANGE, ETAG, HeaderName, IF_RANGE, RANGE};
use hyper::{HeaderMap, Response, StatusCode};
use music_core::{Library, Lyrics, RemoteTrack};
use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufWriter};

use crate::connection::{Desktop, protocol};
use crate::range::parse_content_range;
use crate::server::{TrackHash, TrackLyrics};
use crate::{Error, Result};

const DATA_TIMEOUT: Duration = Duration::from_secs(20);
/// The song counts more than its lyrics.
const LYRICS_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_FAILURES: u32 = 5;
const WRITE_BUFFER: usize = 1024 * 1024;

/// Part of a file on the desktop. Continues on a new connection when the old one breaks.
pub struct RemoteFile {
    desktop: Arc<Desktop>,
    id: i64,
    pub status: StatusCode,
    pub headers: HeaderMap,
    etag: String,
    position: u64,
    end: u64,
    body: Option<Incoming>,
    /// In a row, without any data in between.
    failures: u32,
}

impl RemoteFile {
    /// `range` and `if_range` are HTTP header values.
    pub async fn open(
        desktop: Arc<Desktop>,
        id: i64,
        range: Option<&str>,
        if_range: Option<&str>,
    ) -> Result<Self> {
        let answer = request(&desktop, id, range, if_range).await?;
        let (head, body) = answer.into_parts();
        let text = |name: HeaderName| head.headers.get(name).and_then(|v| v.to_str().ok());
        let etag = text(ETAG).ok_or_else(|| protocol("a file without a version"))?.to_owned();
        let (position, end) = match head.status {
            StatusCode::RANGE_NOT_SATISFIABLE => (0, 0),
            StatusCode::PARTIAL_CONTENT => text(CONTENT_RANGE)
                .and_then(parse_content_range)
                .ok_or_else(|| protocol("a partial file without a range"))?,
            _ => (0, text(CONTENT_LENGTH).and_then(|l| l.parse().ok()).unwrap_or(0)),
        };
        Ok(Self {
            desktop,
            id,
            status: head.status,
            headers: head.headers,
            etag,
            position,
            end,
            body: Some(body),
            failures: 0,
        })
    }

    /// Version of the file, as in [`RemoteTrack::version`].
    pub fn version(&self) -> &str {
        self.etag.trim_matches('"')
    }

    /// The next bytes, or `None` at the end.
    pub async fn next(&mut self) -> Result<Option<Bytes>> {
        while self.position < self.end {
            let body = match &mut self.body {
                Some(body) => body,
                None => match self.resume().await {
                    Ok(body) => self.body.insert(body),
                    Err(Error::Unreachable) => {
                        self.failed().await?;
                        continue;
                    }
                    Err(e) => return Err(e),
                },
            };
            let frame = tokio::time::timeout(DATA_TIMEOUT, body.frame()).await;
            match frame {
                Ok(Some(Ok(frame))) => {
                    if let Ok(data) = frame.into_data()
                        && !data.is_empty()
                    {
                        self.position += data.len() as u64;
                        self.failures = 0;
                        return Ok(Some(data));
                    }
                }
                _ => {
                    self.body = None;
                    self.failed().await?;
                }
            }
        }
        Ok(None)
    }

    async fn failed(&mut self) -> Result<()> {
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            return Err(Error::Unreachable);
        }
        tokio::time::sleep(Duration::from_millis(250) * self.failures).await;
        Ok(())
    }

    async fn resume(&self) -> Result<Incoming> {
        let range = format!("bytes={}-{}", self.position, self.end - 1);
        let answer = request(&self.desktop, self.id, Some(&range), Some(&self.etag)).await?;
        let continues = answer.status() == StatusCode::PARTIAL_CONTENT
            && answer
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range)
                == Some((self.position, self.end));
        if continues { Ok(answer.into_body()) } else { Err(Error::Changed) }
    }
}

async fn request(
    desktop: &Desktop,
    id: i64,
    range: Option<&str>,
    if_range: Option<&str>,
) -> Result<Response<Incoming>> {
    let mut headers = Vec::new();
    headers.extend(range.map(|r| (RANGE, r)));
    headers.extend(if_range.map(|v| (IF_RANGE, v)));
    desktop.get(&format!("/v1/tracks/{id}/file"), &headers).await
}

/// Folder for incomplete files, inside the download folder.
pub fn partial_dir(downloads: &Path) -> PathBuf {
    downloads.join("partial")
}

/// Downloads one track, verifies it and hands it to the library. `received` gets the size of
/// each piece, and first the size of what an earlier attempt left behind.
///
/// Can be dropped at any point. The next call continues.
pub async fn download(
    desktop: &Arc<Desktop>,
    library: &Arc<Library>,
    downloads: &Path,
    track: &RemoteTrack,
    received: &(dyn Fn(u64) + Sync),
) -> Result<()> {
    let remote_id = track.remote_id.ok_or(Error::NotFound)?;
    // Both become part of a file name.
    if !track.extension.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(protocol("a strange file extension"));
    }
    let mut result = Err(Error::Damaged);
    for _ in 0..2 {
        result = fetch(desktop, downloads, track.id, remote_id, received).await;
        if !matches!(result, Err(Error::Damaged | Error::Changed)) {
            break;
        }
    }
    let (partial, version) = result?;
    // They can be in a file of their own on the desktop. Without them the song is still complete.
    let _ = tokio::time::timeout(LYRICS_TIMEOUT, fetch_lyrics(desktop, library, track.id, remote_id)).await;
    let file = downloads.join(file_name(track.id, &version, &track.extension));
    tokio::fs::rename(&partial, &file).await?;
    // Recorded under the version from the catalog even if the desktop has changed the file since.
    // The next scan there gives it a new version, and then it is downloaded again.
    let (library, id, version, path) = (library.clone(), track.id, track.version.clone(), file.clone());
    let used = tokio::task::spawn_blocking(move || library.finish_download(id, &version, &path))
        .await
        .map_err(protocol)??;
    if !used {
        let _ = tokio::fs::remove_file(&file).await;
    }
    Ok(())
}

/// Gets the lyrics of a track and remembers them.
pub async fn fetch_lyrics(
    desktop: &Desktop,
    library: &Library,
    id: i64,
    remote_id: i64,
) -> Result<Option<Lyrics>> {
    let answer: TrackLyrics = desktop.get_json(&format!("/v1/tracks/{remote_id}/lyrics")).await?;
    library.save_remote_lyrics(id, answer.lyrics.as_ref())?;
    Ok(answer.lyrics)
}

/// Completes the partial file and verifies it. Returns its path and version.
async fn fetch(
    desktop: &Arc<Desktop>,
    downloads: &Path,
    id: i64,
    remote_id: i64,
    received: &(dyn Fn(u64) + Sync),
) -> Result<(PathBuf, String)> {
    let dir = partial_dir(downloads);
    tokio::fs::create_dir_all(&dir).await?;
    let earlier = find_partial(&dir, id).await?;
    let mut remote = match &earlier {
        Some((_, version, size)) => {
            // One byte back, so that a complete file still gives a valid range.
            let range = format!("bytes={}-", size - 1);
            RemoteFile::open(desktop.clone(), remote_id, Some(&range), Some(&format!("\"{version}\"")))
                .await?
        }
        None => RemoteFile::open(desktop.clone(), remote_id, None, None).await?,
    };
    let version = remote.version().to_owned();
    if version.is_empty() || !version.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(protocol("a strange file version"));
    }
    let start = if remote.status == StatusCode::PARTIAL_CONTENT { remote.position } else { 0 };
    if let Some((old, ..)) = earlier.filter(|_| start == 0) {
        tokio::fs::remove_file(old).await?;
    }

    let path = dir.join(format!("{id}-{version}.part"));
    let mut file = tokio::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&path).await?;
    file.set_len(start).await?;
    file.seek(std::io::SeekFrom::Start(start)).await?;
    let mut hasher = hash_file(path.clone()).await?;
    received(start);
    let mut out = BufWriter::with_capacity(WRITE_BUFFER, file);
    let copied: Result<()> = async {
        while let Some(data) = remote.next().await? {
            hasher.update(&data);
            out.write_all(&data).await?;
            received(data.len() as u64);
        }
        Ok(())
    }
    .await;
    // Also after a failure, so that the next attempt starts from here.
    out.flush().await?;
    copied?;
    out.get_ref().sync_all().await?;

    let expected: TrackHash = desktop.get_json(&format!("/v1/tracks/{remote_id}/hash")).await?;
    if expected.version != version || expected.blake3 != hasher.finalize().to_hex().as_str() {
        drop(out);
        tokio::fs::remove_file(&path).await?;
        return Err(if expected.version == version { Error::Damaged } else { Error::Changed });
    }
    Ok((path, version))
}

pub async fn hash_file(path: PathBuf) -> Result<blake3::Hasher> {
    let hash = tokio::task::spawn_blocking(move || {
        let mut hasher = blake3::Hasher::new();
        hasher.update_reader(std::fs::File::open(path)?)?;
        Ok::<_, std::io::Error>(hasher)
    });
    Ok(hash.await.map_err(protocol)??)
}

/// Name of a finished download.
pub fn file_name(id: i64, version: &str, extension: &str) -> String {
    format!("{id}-{version}.{extension}")
}

/// Path, version and size of what an earlier attempt left behind.
async fn find_partial(dir: &Path, id: i64) -> Result<Option<(PathBuf, String, u64)>> {
    let prefix = format!("{id}-");
    let mut entries = tokio::fs::read_dir(dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        let version =
            name.to_str().and_then(|n| n.strip_prefix(&prefix)).and_then(|n| n.strip_suffix(".part"));
        if let Some(version) = version {
            let size = entry.metadata().await?.len();
            if size > 0 {
                return Ok(Some((entry.path(), version.to_owned(), size)));
            }
            tokio::fs::remove_file(entry.path()).await?;
        }
    }
    Ok(None)
}
