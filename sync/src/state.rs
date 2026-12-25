//! Small files that hold keys and pairings.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Error, Result};

/// `None` if the file does not exist. A damaged file is an error and not a fresh start, because
/// starting over would silently drop every pairing.
pub fn load<T: DeserializeOwned>(file: &Path) -> Result<Option<T>> {
    match std::fs::read(file) {
        Ok(json) => serde_json::from_slice(&json)
            .map(Some)
            .map_err(|e| Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Replaces the file in one step. On Unix only the owner can read it. On Windows the user's
/// profile folder already sees to that.
pub fn save<T: Serialize>(file: &Path, value: &T) -> Result<()> {
    let temp = file.with_extension("tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out: File = options.open(&temp)?;
    out.write_all(&serde_json::to_vec(value).map_err(std::io::Error::from)?)?;
    out.sync_all()?;
    std::fs::rename(&temp, file)?;
    Ok(())
}

/// `N` random bytes as text that is safe in URLs.
pub fn random_text<const N: usize>() -> String {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the operating system provides random numbers");
    encode(&bytes)
}

pub fn encode(bytes: &[u8]) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode(text: &str) -> Option<Vec<u8>> {
    BASE64_URL_SAFE_NO_PAD.decode(text).ok()
}
