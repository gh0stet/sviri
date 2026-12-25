#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not read tags: {0}")]
    Tags(String),
    /// The song was left as it was.
    #[error("could not save tags: {0}")]
    Edit(String),
    /// The song was left as it was. Only on Windows, which does not replace a file that a program
    /// keeps open.
    #[error("another program is using the song")]
    InUse,
    /// The song is damaged until [`crate::Library::repair_edit`] succeeds.
    #[error("the song was only partly written, and will be repaired from a backup: {0}")]
    HalfWritten(String),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("path is not valid Unicode: {0}")]
    NonUnicodePath(String),
    #[cfg(feature = "watch")]
    #[error("cannot watch folders: {0}")]
    Watch(#[from] notify::Error),
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("these smart playlist rules were made by a newer version of the app")]
    UnsupportedRules,
    #[error("the library was created by a newer version of the app")]
    NewerDatabase,
}

pub type Result<T> = std::result::Result<T, Error>;
