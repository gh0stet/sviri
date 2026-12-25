use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not load {path}: {source}")]
    Library { path: PathBuf, source: libloading::Error },
    #[error("libmpv has client API {0}.{1}, but version 2 is needed")]
    LibraryVersion(u32, u32),
    #[error("libmpv could not start. On Linux and macOS the LC_NUMERIC locale must be \"C\"")]
    Create,
    #[error("libmpv: {action}: {message}")]
    Mpv { action: String, message: String },
    #[error("not an absolute path: {0}")]
    RelativePath(PathBuf),
    #[error("the path cannot be passed to libmpv: {0}")]
    UnsupportedPath(PathBuf),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
