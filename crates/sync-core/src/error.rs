use std::io;

use crate::path::InvalidPath;
use crate::remote::RemoteError;

pub type SyncResult<T> = Result<T, SyncError>;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("Dateizugriff fehlgeschlagen: {0}")]
    Io(#[from] io::Error),
    #[error("Zustandsdatenbank: {0}")]
    State(#[from] rusqlite::Error),
    #[error("Server: {0}")]
    Remote(#[from] RemoteError),
    #[error("Download von {0} ist beschädigt (Prüfsumme stimmt nicht)")]
    ChecksumMismatch(crate::path::SyncPath),
    #[error(transparent)]
    InvalidPath(#[from] InvalidPath),
}
