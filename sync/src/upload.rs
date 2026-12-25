//! The phone side of copying its own songs to the desktop.

use std::path::Path;
use std::sync::Arc;

use bytes::Bytes;
use hyper::Method;
use music_core::{Library, Upload, sound_of_song};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::connection::{Desktop, json, protocol};
use crate::receive::{Finished, Offer, OfferAnswer, PIECE, Received};
use crate::transfer::hash_file;
use crate::{Error, Result};

/// Copies one song, unless the desktop has it. `sent` gets the size of each piece, and first the
/// size of what is there from an earlier attempt.
///
/// Can be dropped at any point. The next call continues.
pub async fn upload(
    desktop: &Desktop,
    library: &Arc<Library>,
    song: &Upload,
    sent: &(dyn Fn(u64) + Sync),
) -> Result<()> {
    let mut result = Err(Error::Damaged);
    for _ in 0..2 {
        result = attempt(desktop, library, song, sent).await;
        if !matches!(result, Err(Error::Damaged)) {
            break;
        }
    }
    result
}

async fn attempt(
    desktop: &Desktop,
    library: &Arc<Library>,
    song: &Upload,
    sent: &(dyn Fn(u64) + Sync),
) -> Result<()> {
    let offer = offer(library, song).await?;
    let answer: OfferAnswer = match desktop.post_json("/v1/uploads", &offer).await {
        // This request finds nothing by design, so the desktop does not know the request itself.
        Err(Error::NotFound) => return Err(Error::DesktopTooOld),
        answer => answer?,
    };
    if answer.track.is_some() {
        return Ok(());
    }
    if answer.received > offer.size {
        return Err(protocol("more than the whole file"));
    }
    // It becomes part of a path.
    if !answer.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.') {
        return Err(protocol("a strange name for the transfer"));
    }
    let mut file = tokio::fs::File::open(&song.file).await?;
    let mut position = answer.received;
    file.seek(std::io::SeekFrom::Start(position)).await?;
    sent(position);
    while position < offer.size {
        let mut piece = Vec::with_capacity(PIECE);
        let left = (offer.size - position).min(PIECE as u64);
        (&mut file).take(left).read_to_end(&mut piece).await?;
        if piece.is_empty() {
            // It has become shorter.
            return Err(Error::Damaged);
        }
        let size = piece.len() as u64;
        let path = format!("/v1/uploads/{}?offset={position}", answer.id);
        let _: Received = json(desktop.send(Method::PUT, &path, &[], Bytes::from(piece)).await?).await?;
        position += size;
        sent(size);
    }
    let _: Finished = desktop.post_json(&format!("/v1/uploads/{}/finish", answer.id), &offer).await?;
    Ok(())
}

async fn offer(library: &Arc<Library>, song: &Upload) -> Result<Offer> {
    let name = file_name(&song.file)?;
    let size = tokio::fs::metadata(&song.file).await?.len();
    let (known, track, file) = (library.clone(), song.track, song.file.clone());
    let sound = tokio::task::spawn_blocking(move || match known.own_sound(track)? {
        Some(sound) => Ok(sound.sound),
        None => sound_of_song(&file),
    });
    Ok(Offer {
        name,
        size,
        blake3: hash_file(song.file.clone()).await?.finalize().to_hex().to_string(),
        duration_ms: song.duration_ms,
        sound: sound.await.map_err(protocol)??,
    })
}

fn file_name(file: &Path) -> Result<String> {
    let name = file.file_name().and_then(|n| n.to_str());
    name.map(str::to_owned).ok_or(Error::Refused)
}
