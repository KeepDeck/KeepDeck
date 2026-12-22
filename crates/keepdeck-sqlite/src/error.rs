//! What can go wrong, as codes with their data. The words in a `detail` are
//! the world's — SQLite's or the system's — for a report, never to decide by.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Another opener holds the database: it may be let go.
    Busy,
    /// No room on the disk.
    DiskFull,
    /// A database whose pages do not hold together.
    Damaged { detail: String },
    /// No SQLite database at all.
    NotADatabase { detail: String },
    /// The disk refused a step on the file at `path`.
    Refused { step: Step, path: PathBuf, detail: String },
    /// The disk refused SQLite, reading or writing a database it has open.
    Io { detail: String },
    /// Anything else SQLite refused: trying again changes nothing.
    Other { detail: String },
}

/// What was being done when the disk refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Opening a database only to read it.
    OpenToRead,
    /// Copying a database file.
    CopyFile,
    /// Giving a checked copy its name.
    PlaceCopy,
    /// Moving a database aside before another takes its place.
    MoveAside,
    /// Putting a restored database in place.
    PlaceRestored,
    /// Asking how much room a disk has.
    FreeSpace,
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn refused(step: Step, path: &Path, error: impl Into<std::io::Error>) -> Error {
    Error::Refused { step, path: path.to_path_buf(), detail: error.into().to_string() }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Error {
        use rusqlite::ErrorCode as Code;
        let detail = error.to_string();
        match error.sqlite_error_code() {
            Some(Code::DatabaseBusy | Code::DatabaseLocked) => Error::Busy,
            Some(Code::DiskFull) => Error::DiskFull,
            Some(Code::DatabaseCorrupt) => Error::Damaged { detail },
            Some(Code::NotADatabase) => Error::NotADatabase { detail },
            Some(Code::SystemIoFailure | Code::CannotOpen | Code::ReadOnly | Code::PermissionDenied) => Error::Io { detail },
            _ => Error::Other { detail },
        }
    }
}
