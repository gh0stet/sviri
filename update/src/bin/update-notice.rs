//! Makes keys and update notices. Used by the release workflow.
//!
//! ```text
//! update-notice new-key                        prints a secret key, then its public key
//! update-notice sign VERSION URL INSTALLER     prints the signed notice
//! update-notice check NOTICE INSTALLER         fails unless the released app would accept both
//! ```
//!
//! `sign` takes the secret key from UPDATE_SIGNING_KEY and what is new from standard input.

use std::error::Error;
use std::io::{Read, Write};
use std::path::Path;

use music_update::{
    LIBRARY, RELEASE_KEYS, Release, check_installer, measure, new_secret_key, open, public_key, sign,
};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new-key"] => {
            let secret = new_secret_key();
            println!("{secret}\n{}", public_key(&secret)?);
        }
        ["sign", version, url, installer] => {
            let secret = std::env::var("UPDATE_SIGNING_KEY").map_err(|_| "UPDATE_SIGNING_KEY is not set")?;
            let mut notes = String::new();
            std::io::stdin().read_to_string(&mut notes)?;
            let (size, sha256) = measure(Path::new(installer))?;
            let release = Release {
                version: version.into(),
                url: url.into(),
                size,
                sha256,
                notes: notes.trim().into(),
                library: LIBRARY,
            };
            let signed = sign(&release, &secret)?;
            // Catches a mistake here before users would.
            open(&signed, &[public_key(&secret)?])?;
            std::io::stdout().write_all(&signed)?;
        }
        ["check", notice, installer] => {
            check_installer(Path::new(installer), &open(&std::fs::read(notice)?, &RELEASE_KEYS)?)?;
        }
        _ => {
            return Err(
                "usage: update-notice new-key | sign VERSION URL INSTALLER | check NOTICE INSTALLER".into()
            );
        }
    }
    Ok(())
}
