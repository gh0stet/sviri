#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Library(#[from] music_core::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("this is not a pairing code")]
    BadPairingCode,
    #[error("the pairing code is from a newer version of the app")]
    NewerPairingCode,
    #[error("the pairing code was already used or has expired")]
    PairingRefused,
    #[error("the desktop could not be reached")]
    Unreachable,
    #[error("the desktop no longer accepts this device")]
    NotPaired,
    #[error("the desktop does not have this track")]
    NotFound,
    #[error("the desktop cannot read this file right now")]
    Unavailable,
    #[error("the file arrived damaged")]
    Damaged,
    #[error("the file changed on the desktop during the transfer")]
    Changed,
    #[error("cancelled")]
    Cancelled,
    #[error("unexpected answer from the other device: {0}")]
    Protocol(String),
    #[error("the certificate could not be set up: {0}")]
    Certificate(String),
}

impl Error {
    /// Trying the next track makes no sense after these.
    pub(crate) fn ends_downloads(&self) -> bool {
        matches!(self, Self::Io(_) | Self::Library(_) | Self::Unreachable | Self::NotPaired | Self::Cancelled)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
