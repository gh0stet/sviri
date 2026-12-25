//! The desktop side of copying songs from a phone to the desktop.
//!
//! A file arrives in pieces, outside of the library. Only when it is complete and proves to be a
//! song does it get a name in the user's folder. It never replaces a file there.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::Json;
use axum::body::{Body, to_bytes};
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::StatusCode;
use music_core::{Library, is_audio, sound_of_song};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

use crate::server::{Answer, Shared};

/// Largest piece of a file in one request.
pub const PIECE: usize = 1024 * 1024;
const PIECE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_SIZE: u64 = 4 * 1024 * 1024 * 1024;
/// Folder inside the first folder of the library, as long as the user has not picked another.
const DEFAULT_FOLDER: &str = "From phone";
/// A phone that has not continued by then has given up.
const KEEP_PARTIAL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Most file systems allow 255 bytes. This leaves room for a number and the extension.
const MAX_NAME: usize = 200;

/// A song that the phone wants to copy here.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Offer {
    /// File name with its extension.
    pub name: String,
    pub size: u64,
    /// Of the whole file, in hex.
    pub blake3: String,
    pub duration_ms: i64,
    /// See [`music_core::Sound::sound`].
    pub sound: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct OfferAnswer {
    /// The song is already here. Nothing has to be sent.
    #[serde(default)]
    pub track: Option<i64>,
    /// Name of the transfer for the other requests.
    #[serde(default)]
    pub id: String,
    /// So much of the file is here from an earlier attempt.
    #[serde(default)]
    pub received: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Received {
    pub received: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Finished {
    pub track: i64,
}

#[derive(Deserialize)]
pub struct Offset {
    offset: u64,
}

pub struct Inbox {
    /// Incomplete files.
    dir: PathBuf,
    folder: Mutex<Option<PathBuf>>,
    /// Two files at once could be the same song.
    finishing: Mutex<()>,
}

impl Inbox {
    pub fn new(dir: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let modified = entry.metadata().and_then(|m| m.modified());
            if modified.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > KEEP_PARTIAL)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Ok(Self { dir, folder: Mutex::new(None), finishing: Mutex::new(()) })
    }

    pub fn set_folder(&self, folder: Option<PathBuf>) {
        *lock(&self.folder) = folder;
    }

    /// Where new songs go. `None` if that is not in the library, or its drive is not connected.
    pub fn folder(&self, library: &Library) -> music_core::Result<Option<PathBuf>> {
        let folders = library.folders()?;
        if let Some(picked) = &*lock(&self.folder) {
            let inside = folders.iter().any(|f| picked.starts_with(f));
            return Ok((inside && picked.is_dir()).then(|| picked.clone()));
        }
        Ok(folders.iter().map(Path::new).find(|f| f.is_dir()).map(|f| f.join(DEFAULT_FOLDER)))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// `POST /v1/uploads`
pub async fn offer(State(shared): State<Arc<Shared>>, Json(offer): Json<Offer>) -> Answer<Json<OfferAnswer>> {
    run(move || {
        let extension = check(&offer)?;
        if let Some(track) = find(&shared, &offer, &extension)? {
            return Ok(Json(OfferAnswer { track: Some(track), id: String::new(), received: 0 }));
        }
        shared.inbox.folder(&shared.library).map_err(internal)?.ok_or(StatusCode::CONFLICT)?;
        let id = format!("{}.{extension}", offer.blake3);
        let partial = shared.inbox.dir.join(&id);
        let file = std::fs::OpenOptions::new().create(true).append(true).open(partial).map_err(disk)?;
        let received = file.metadata().map_err(disk)?.len();
        if received > offer.size {
            file.set_len(0).map_err(disk)?;
            return Ok(Json(OfferAnswer { track: None, id, received: 0 }));
        }
        Ok(Json(OfferAnswer { track: None, id, received }))
    })
    .await
}

/// `PUT /v1/uploads/{id}?offset=`. Sending the same piece twice does no harm.
pub async fn piece(
    State(shared): State<Arc<Shared>>,
    UrlPath(id): UrlPath<String>,
    Query(Offset { offset }): Query<Offset>,
    body: Body,
) -> Answer<Json<Received>> {
    if !is_id(&id) {
        return Err(StatusCode::NOT_FOUND);
    }
    let body = tokio::time::timeout(PIECE_TIMEOUT, to_bytes(body, PIECE));
    let bytes = body.await.map_err(|_| StatusCode::REQUEST_TIMEOUT)?.map_err(|_| StatusCode::BAD_REQUEST)?;
    let path = shared.inbox.dir.join(id);
    // It was made by the offer.
    let mut file =
        tokio::fs::OpenOptions::new().write(true).open(path).await.map_err(|_| StatusCode::NOT_FOUND)?;
    let size = file.metadata().await.map_err(disk)?.len();
    let end = offset.checked_add(bytes.len() as u64).filter(|end| offset <= size && *end <= MAX_SIZE);
    let end = end.ok_or(StatusCode::BAD_REQUEST)?;
    file.seek(std::io::SeekFrom::Start(offset)).await.map_err(disk)?;
    file.write_all(&bytes).await.map_err(disk)?;
    file.flush().await.map_err(disk)?;
    Ok(Json(Received { received: end.max(size) }))
}

/// `POST /v1/uploads/{id}/finish`. If the answer gets lost, asking again gives the same one.
pub async fn finish(
    State(shared): State<Arc<Shared>>,
    UrlPath(id): UrlPath<String>,
    Json(offer): Json<Offer>,
) -> Answer<Json<Finished>> {
    run(move || {
        let extension = check(&offer)?;
        if id != format!("{}.{extension}", offer.blake3) {
            return Err(StatusCode::BAD_REQUEST);
        }
        let _guard = lock(&shared.inbox.finishing);
        let partial = shared.inbox.dir.join(&id);
        if let Some(track) = find(&shared, &offer, &extension)? {
            let _ = std::fs::remove_file(partial);
            return Ok(Json(Finished { track }));
        }
        let mut hasher = blake3::Hasher::new();
        // Windows only flushes a file that is open for writing.
        let file = std::fs::OpenOptions::new().read(true).write(true).open(&partial);
        let file = file.map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
        file.sync_all().map_err(disk)?;
        hasher.update_reader(&file).map_err(disk)?;
        drop(file);
        if hasher.finalize().to_hex().as_str() != offer.blake3 {
            let _ = std::fs::remove_file(partial);
            return Err(StatusCode::UNPROCESSABLE_ENTITY);
        }
        let Ok(sound) = sound_of_song(&partial) else {
            let _ = std::fs::remove_file(partial);
            return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        };
        let folder = shared.inbox.folder(&shared.library).map_err(internal)?.ok_or(StatusCode::CONFLICT)?;
        std::fs::create_dir_all(&folder).map_err(disk)?;
        let target = reserve(&folder, &safe_name(&offer.name), &extension).map_err(disk)?;
        let added = shared.library.add_file(&target, &sound, || move_file(&partial, &target));
        let track = added.map_err(|e| {
            // Either the empty file that kept the name, or a copy of what the phone still has.
            let _ = std::fs::remove_file(&target);
            match e {
                music_core::Error::Io(e) => disk(e),
                e => internal(e),
            }
        })?;
        Ok(Json(Finished { track }))
    })
    .await
}

async fn run<T: Send + 'static>(work: impl FnOnce() -> Answer<T> + Send + 'static) -> Answer<T> {
    tokio::task::spawn_blocking(work).await.map_err(internal)?
}

fn internal(_: impl std::fmt::Debug) -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}

fn disk(e: std::io::Error) -> StatusCode {
    match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => StatusCode::INSUFFICIENT_STORAGE,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
}

/// Returns the extension of the file, in lower case.
fn check(offer: &Offer) -> Answer<String> {
    let name = Path::new(&offer.name);
    if !is_audio(name) {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    if !is_hash(&offer.blake3) || !(1..=MAX_SIZE).contains(&offer.size) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let extension = name.extension().and_then(|e| e.to_str()).unwrap_or_default();
    Ok(extension.to_ascii_lowercase())
}

fn find(shared: &Shared, offer: &Offer, extension: &str) -> Answer<Option<i64>> {
    shared.library.find_sound(&offer.sound, offer.duration_ms, extension).map_err(internal)
}

fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// It becomes part of a path.
fn is_id(text: &str) -> bool {
    text.split_once('.').is_some_and(|(hash, extension)| {
        is_hash(hash)
            && (1..=8).contains(&extension.len())
            && extension.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Turns a file name from another device into one, without the extension, that every system
/// accepts and that cannot lead out of its folder.
fn safe_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let allowed = |c: char| if c.is_control() || r#"<>:"|?*"#.contains(c) { '_' } else { c };
    let mut stem: String = stem.chars().map(allowed).collect();
    while stem.len() > MAX_NAME {
        stem.pop();
    }
    // A dot in front hides the file, and Windows drops dots and spaces at the end.
    let stem = stem.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if stem.is_empty() {
        return "Song".into();
    }
    // Windows reserves these, whatever follows the first dot.
    let device = stem.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = device.strip_prefix("COM").or(device.strip_prefix("LPT"));
    let reserved = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&device.as_str())
        || numbered.is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| "0123456789¹²³".contains(c)));
    if reserved { format!("_{stem}") } else { stem.to_owned() }
}

/// Makes an empty file under a name that was free until now.
fn reserve(folder: &Path, stem: &str, extension: &str) -> std::io::Result<PathBuf> {
    let mut number = 1;
    loop {
        let name = if number == 1 { stem.to_owned() } else { format!("{stem} ({number})") };
        let path = folder.join(format!("{name}.{extension}"));
        match std::fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Replaces the empty file `to`.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Another drive, most likely. The song gets its name when it is complete.
    let copy = to.with_extension("part");
    let copied = std::fs::File::create_new(&copy).and_then(|mut out| {
        std::io::copy(&mut std::fs::File::open(from)?, &mut out)?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&copy, to)
    });
    if copied.is_err() {
        let _ = std::fs::remove_file(copy);
        return copied;
    }
    let _ = std::fs::remove_file(from);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_safe() {
        for (name, safe) in [
            ("Моята песен.mp3", "Моята песен"),
            ("a.b.mp3", "a.b"),
            ("../../etc/passwd.mp3", "passwd"),
            (r"C:\Windows\x.mp3", "x"),
            ("AC/DC: \"T.N.T.\"?.mp3", "DC_ _T.N.T.__"),
            ("...mp3", "Song"),
            (".hidden.mp3", "hidden"),
            ("con.mp3", "_con"),
            ("Com1.live.mp3", "_Com1.live"),
            ("Concert.mp3", "Concert"),
            ("a\0b\n.mp3", "a_b_"),
            ("end. .mp3", "end"),
        ] {
            assert_eq!(safe_name(name), safe, "{name:?}");
        }
        assert!(safe_name(&format!("{}.mp3", "я".repeat(300))).len() <= MAX_NAME);
    }

    #[test]
    fn transfer_ids_cannot_leave_the_folder() {
        let hash = "0f".repeat(32);
        assert!(is_id(&format!("{hash}.mp3")));
        for id in
            ["", "a.mp3", "../x", &hash, &format!("{hash}."), &format!("{hash}./a"), &format!("{hash}.a.b")]
        {
            assert!(!is_id(id), "{id}");
        }
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.mp3", "a (2).mp3", "a (3).mp3"] {
            assert_eq!(reserve(dir.path(), "a", "mp3").unwrap(), dir.path().join(name));
        }
    }
}
