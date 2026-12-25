use std::path::Path;

use anyhow::{Result, ensure};
use music_update::{LIBRARY, RELEASE_KEYS};

const _: () = assert!(LIBRARY == music_core::LIBRARY_VERSION, "raise LIBRARY in update/src/lib.rs");

/// A version of the app that can be installed.
pub struct Release {
    pub version: String,
    /// Where the installer is.
    pub url: String,
    pub size: i64,
    /// Of the installer, in hex.
    pub sha256: String,
    /// What is new, as plain text.
    pub notes: String,
}

/// Returns the release in a signed notice, or nothing if it is not newer than `current`. Fails if
/// the notice is not signed with one of `keys`, or with a key of real releases when that is empty.
/// Also fails if the release cannot open the library of this app, which happens to test versions.
pub fn newer_release(notice: Vec<u8>, current: String, keys: Vec<String>) -> Result<Option<Release>> {
    let release = if keys.is_empty() {
        music_update::open(&notice, &RELEASE_KEYS)?
    } else {
        music_update::open(&notice, &keys)?
    };
    if !music_update::is_newer(&release.version, &current)? {
        return Ok(None);
    }
    ensure!(
        release.library >= LIBRARY,
        "{} is out, but it cannot open the library of this test version. Wait for a later one",
        release.version
    );
    Ok(Some(Release {
        version: release.version,
        url: release.url,
        size: release.size as i64,
        sha256: release.sha256,
        notes: release.notes,
    }))
}

/// Fails unless the file is the installer that the notice promised.
pub fn check_installer(path: String, release: Release) -> Result<()> {
    let release = music_update::Release {
        version: release.version,
        url: release.url,
        size: release.size as u64,
        sha256: release.sha256,
        notes: release.notes,
        library: LIBRARY,
    };
    Ok(music_update::check_installer(Path::new(&path), &release)?)
}
