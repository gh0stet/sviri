use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageReader, Limits};

use crate::Result;

/// Sharp at 64 logical pixels on a 4x phone screen, and still only a few kilobytes.
pub const THUMB_SIZE: u32 = 256;

/// Thumbnails on disk, named by the hash of the original picture.
pub struct ArtStore {
    dir: PathBuf,
}

impl ArtStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn path(&self, key: &str) -> PathBuf {
        // Two-character subfolders keep any one folder from holding thousands of files.
        self.dir.join(key.get(..2).unwrap_or("_")).join(format!("{key}.jpg"))
    }

    /// Stores a thumbnail for an encoded picture and returns its key. Does the expensive decode
    /// only once per distinct picture.
    pub fn add(&self, encoded: &[u8]) -> Result<String> {
        let key = blake3::hash(encoded).to_hex()[..32].to_owned();
        let path = self.path(&key);
        if !path.exists() {
            let mut reader = ImageReader::new(Cursor::new(encoded)).with_guessed_format()?;
            // Tags are untrusted input: a tiny file can claim to be a gigantic picture.
            let mut limits = Limits::default();
            limits.max_image_width = Some(10_000);
            limits.max_image_height = Some(10_000);
            limits.max_alloc = Some(256 * 1024 * 1024);
            reader.limits(limits);
            self.write(&path, &reader.decode()?)?;
        }
        Ok(key)
    }

    pub(crate) fn write(&self, path: &Path, picture: &DynamicImage) -> Result<()> {
        let side = picture.width().min(picture.height()).max(1);
        let square =
            picture.crop_imm((picture.width() - side) / 2, (picture.height() - side) / 2, side, side);
        let thumb = if side > THUMB_SIZE { square.thumbnail_exact(THUMB_SIZE, THUMB_SIZE) } else { square };
        let mut jpeg = Vec::with_capacity(16 * 1024);
        thumb.to_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, 82))?;

        Self::replace(path, &jpeg)
    }

    /// Stores a finished thumbnail under a key that another device computed.
    pub fn add_thumbnail(&self, key: &str, jpeg: &[u8]) -> Result<()> {
        Self::replace(&self.path(key), jpeg)
    }

    /// Writes then renames, so a crash or a parallel worker never leaves half a picture.
    fn replace(path: &Path, jpeg: &[u8]) -> Result<()> {
        static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

        std::fs::create_dir_all(path.parent().expect("thumbnail path has a folder"))?;
        let temp = path.with_extension(format!("{}.tmp", NEXT_TEMP.fetch_add(1, Ordering::Relaxed)));
        std::fs::write(&temp, jpeg)?;
        std::fs::rename(&temp, path)?;
        Ok(())
    }
}
