use crate::{Result, Web};

/// The front cover of an album, 500 pixels wide. That is sharp in the app and adds little to a song.
pub fn front(web: &dyn Web, release_group: &str) -> Result<Option<Vec<u8>>> {
    let picture = web.get(&format!("https://coverartarchive.org/release-group/{release_group}/front-500"))?;
    // What the song files can hold. Anything else is an error page.
    Ok(picture.filter(|p| p.starts_with(&[0xFF, 0xD8, 0xFF]) || p.starts_with(b"\x89PNG")))
}
