//! Says which version of the app is the newest, in a way that only we can.
//!
//! Every release has a small file, the notice. It names the newest version, where its installer is
//! and what the installer hashes to, and it is signed with Ed25519. The app trusts nothing else:
//! not the server, not the connection, and not the installer before its hash was checked.
//!
//! See `docs/releasing.md` for the keys and how a release is made.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use ring::digest::{Context, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

/// The public keys of real releases. Any one of them is enough. The second is a spare that is kept
/// offline, for the day the first is lost or stolen.
pub const RELEASE_KEYS: [&str; 2] =
    ["/98D1AhKOaddZCqQJPjmXg07m64RDNTwQTtPeFwCXBs=", "DcTrOcBnKt4rXBjubDDfpXLi8Xm88NksPXHrr5PKDVg="];

/// The version of the library that this app makes. The app does not build when this is not the one
/// of `music_core`.
pub const LIBRARY: u32 = 8;

/// Goes in front of what is signed, so that a signature can never mean anything else.
const PURPOSE: &str = "music app update notice 1\n";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the answer is not an update notice")]
    Unreadable,
    #[error("the update notice is not signed by the makers of this app")]
    Untrusted,
    #[error("the downloaded installer is damaged or was changed")]
    WrongFile,
    #[error("not a key")]
    BadKey,
    #[error("{0} is not a version like 1.2.3")]
    BadVersion(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A version of the app that can be installed. Fields that this version does not know are ignored,
/// so later versions can add some.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// Where the installer is.
    pub url: String,
    pub size: u64,
    /// Of the installer, in hex.
    pub sha256: String,
    /// What is new, as plain text.
    #[serde(default)]
    pub notes: String,
    /// The version of the library that it makes. It cannot open a later one, which test versions of
    /// the app can have.
    #[serde(default = "library_before_notices_said_it")]
    pub library: u32,
}

/// That of 0.5.0. The versions before it are older, but nobody is offered those any more.
fn library_before_notices_said_it() -> u32 {
    7
}

/// What the file of a release looks like. `notice` is a [`Release`] as JSON inside a string, so
/// that the signed bytes survive any reformatting.
#[derive(Serialize, Deserialize)]
struct Signed {
    notice: String,
    signature: String,
}

/// Returns the release in a signed notice if one of `keys` has signed it.
pub fn open(signed: &[u8], keys: &[impl AsRef<str>]) -> Result<Release> {
    let signed: Signed = serde_json::from_slice(signed).map_err(|_| Error::Unreadable)?;
    let signature = BASE64_STANDARD.decode(&signed.signature).map_err(|_| Error::Unreadable)?;
    let message = message(&signed.notice);
    let trusted = keys.iter().any(|key| {
        BASE64_STANDARD
            .decode(key.as_ref())
            .is_ok_and(|key| UnparsedPublicKey::new(&ED25519, key).verify(&message, &signature).is_ok())
    });
    if !trusted {
        return Err(Error::Untrusted);
    }
    let release: Release = serde_json::from_str(&signed.notice).map_err(|_| Error::Unreadable)?;
    parse(&release.version)?;
    Ok(release)
}

/// Makes the file that [`open`] reads.
pub fn sign(release: &Release, secret_key: &str) -> Result<Vec<u8>> {
    parse(&release.version)?;
    let notice = serde_json::to_string(release).expect("a release is plain data");
    let signature = BASE64_STANDARD.encode(key_pair(secret_key)?.sign(&message(&notice)));
    Ok(serde_json::to_vec_pretty(&Signed { notice, signature }).expect("strings are plain data"))
}

fn message(notice: &str) -> Vec<u8> {
    [PURPOSE, notice].concat().into_bytes()
}

/// A new secret key. It is the seed of the key pair, in base64.
pub fn new_secret_key() -> String {
    let mut seed = [0; 32];
    SystemRandom::new().fill(&mut seed).expect("the system has random numbers");
    BASE64_STANDARD.encode(seed)
}

pub fn public_key(secret_key: &str) -> Result<String> {
    Ok(BASE64_STANDARD.encode(key_pair(secret_key)?.public_key()))
}

fn key_pair(secret_key: &str) -> Result<Ed25519KeyPair> {
    let seed = BASE64_STANDARD.decode(secret_key.trim()).map_err(|_| Error::BadKey)?;
    Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| Error::BadKey)
}

/// Whether `version` comes after `current`.
pub fn is_newer(version: &str, current: &str) -> Result<bool> {
    Ok(parse(version)? > parse(current)?)
}

fn parse(version: &str) -> Result<[u32; 3]> {
    let parts: Option<Vec<u32>> = version.split('.').map(|part| part.parse().ok()).collect();
    parts.and_then(|parts| parts.try_into().ok()).ok_or_else(|| Error::BadVersion(version.into()))
}

/// Size and SHA-256 of a file.
pub fn measure(path: &Path) -> Result<(u64, String)> {
    let mut file = File::open(path)?;
    let mut hash = Context::new(&SHA256);
    let mut buffer = vec![0; 1 << 16];
    let mut size = 0;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        size += n as u64;
    }
    let hex = hash.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    Ok((size, hex))
}

/// Fails unless the file is the installer that the notice promised.
pub fn check_installer(path: &Path, release: &Release) -> Result<()> {
    let (size, sha256) = measure(path)?;
    if size == release.size && sha256.eq_ignore_ascii_case(&release.sha256) {
        Ok(())
    } else {
        Err(Error::WrongFile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> Release {
        Release {
            version: "1.2.3".into(),
            url: "https://example.com/setup.exe".into(),
            size: 5,
            sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824".into(),
            notes: "Ünïcode\nand a second line".into(),
            library: 9,
        }
    }

    #[test]
    fn a_signed_notice_opens_with_any_trusted_key() {
        let (secret, other) = (new_secret_key(), new_secret_key());
        let keys = [public_key(&other).unwrap(), public_key(&secret).unwrap()];
        let signed = sign(&release(), &secret).unwrap();
        assert_eq!(open(&signed, &keys).unwrap(), release());
        assert!(matches!(open(&signed, &keys[..1]), Err(Error::Untrusted)));
        assert!(matches!(open(&signed, &RELEASE_KEYS), Err(Error::Untrusted)));
    }

    #[test]
    fn a_changed_notice_is_refused() {
        let secret = new_secret_key();
        let keys = [public_key(&secret).unwrap()];
        let signed = String::from_utf8(sign(&release(), &secret).unwrap()).unwrap();
        let changed = signed.replace("example.com", "example.org");
        assert_ne!(signed, changed);
        assert!(matches!(open(changed.as_bytes(), &keys), Err(Error::Untrusted)));
        for junk in ["", "{}", "<html>Not found</html>"] {
            assert!(matches!(open(junk.as_bytes(), &keys), Err(Error::Unreadable)), "{junk}");
        }
    }

    #[test]
    fn a_notice_of_an_old_version_opens() {
        let old = r#"{"version":"0.5.0","url":"https://example.com","size":5,"sha256":"","notes":""}"#;
        assert_eq!(serde_json::from_str::<Release>(old).unwrap().library, 7);
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.9").unwrap());
        assert!(!is_newer("0.9.9", "0.10.0").unwrap());
        assert!(!is_newer("1.0.0", "1.0.0").unwrap());
        for bad in ["", "1.0", "1.0.0.0", "1.0.x", "1.0.0+3"] {
            assert!(is_newer(bad, "1.0.0").is_err(), "{bad}");
        }
    }

    #[test]
    fn only_the_promised_installer_passes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("setup.exe");
        std::fs::write(&path, "hello").unwrap();
        check_installer(&path, &release()).unwrap();
        for wrong in ["hellO", "hell", "hello!"] {
            std::fs::write(&path, wrong).unwrap();
            assert!(matches!(check_installer(&path, &release()), Err(Error::WrongFile)), "{wrong}");
        }
    }

    #[test]
    fn the_release_keys_are_keys() {
        for key in RELEASE_KEYS {
            assert_eq!(BASE64_STANDARD.decode(key).unwrap().len(), 32);
        }
        assert_ne!(RELEASE_KEYS[0], RELEASE_KEYS[1]);
    }
}
