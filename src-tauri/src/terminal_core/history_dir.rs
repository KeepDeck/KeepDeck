//! The per-instance history directory: a private root its owner chooses, a
//! short startup lock, and a published run directory whose own lock is held
//! for as long as the owner keeps it.
//!
//! Root layout:
//! - `.startup-lock` — our format marker (`ROOT_FORMAT`) and the short
//!   startup lock serializing prepare/publish (and, later, confirmed cleanup).
//! - `.staging-<id>` — a run directory being built, never published unlocked.
//! - `run-<id>` — a published instance directory.
//!
//! Each instance directory contains only `lock` at creation: an owner-only
//! regular file holding `INSTANCE_FORMAT`, the instance id, and the exclusive
//! lock of the instance. The name and lock contents let a later cleanup
//! distinguish our leftovers from foreign objects.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use crate::fs_beneath::{self as fsb, Publish};

mod cleanup;

const STAGING_PREFIX: &str = ".staging-";
const RUN_PREFIX: &str = "run-";
const LOCK_FILE: &str = "lock";
const STARTUP_LOCK: &str = ".startup-lock";

/// Format marker in the root's startup lock file.
const ROOT_FORMAT: &[u8] = b"KEEPDECK-HISTORY-ROOT 1\n";
/// Format prefix in every instance lock file, followed by the instance id and
/// a newline.
const INSTANCE_FORMAT: &[u8] = b"KEEPDECK-HISTORY-LOCK 1\n";

#[derive(Debug)]
pub(crate) enum Error {
    Io(io::Error),
    Refused(Refusal),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Refused(reason) => write!(f, "directory refused ({reason:?})"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Why the per-instance directory could not be acquired safely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    RootOwner,
    RootKind,
    RootPrivate,
    LockOwner,
    LockKind,
    LockPrivate,
    LockFormat,
    LockBusy,
}

/// The outcome of consuming a HistoryDir on shutdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryClose {
    /// The run directory and its lock were removed, or were already gone.
    Closed,
    /// The run was left, whole or in part. A later startup reaps it only by
    /// its lock file and confirmed contents: once the lock file is gone and
    /// the empty directory could not be removed, nothing says whose it is, so
    /// it stays, as no directory is removed by its name alone.
    Retained,
}

/// The private history directory of one instance. Keep this value alive for
/// as long as the directory is used: its lock descriptor is released only
/// when this owner is passed to `close` or dropped, never by passing its path.
pub(crate) struct HistoryDir {
    path: PathBuf,
    root: PathBuf,
    name: OsString,
    id: String,
    lock: File,
}

impl HistoryDir {
    /// Creates and publishes one instance directory under `root`, holding
    /// its exclusive instance lock. The root is created private if absent,
    /// or validated without changing its permissions if present.
    pub(crate) fn create(root: &Path) -> Result<Self, Error> {
        let root_dir = open_or_create_root(root)?;
        let startup_lock = open_startup_lock(&root_dir)?;

        // Confirmed leftovers of earlier runs are reaped here, while the short
        // startup lock is held over preparation and publication.
        cleanup::reap(&root_dir);
        let result = stage_and_publish(&root_dir, root);
        drop(startup_lock);
        result
    }

    /// The published directory's path. Borrowing it does not release the
    /// instance lock held by this owner.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Consumes this owner on normal shutdown: verifies the held lock and the
    /// published run through the validated parent root, removes only this
    /// run's confirmed contents or its lone lock, and removes the empty run
    /// directory. The instance lock is held until the operation ends. If the
    /// run is not safely confirmed or removal fails, what is left of it stays
    /// and `Retained` is returned.
    pub(crate) fn close(self) -> Result<HistoryClose, Error> {
        let HistoryDir {
            root,
            name,
            id,
            lock,
            ..
        } = self;
        let Some(root_dir) = open_existing_root(&root)? else {
            return Ok(HistoryClose::Closed);
        };
        let outcome = cleanup::close_held(&root_dir, &name, &id, &lock);
        drop(lock);
        Ok(match outcome {
            cleanup::ClosedRun::Closed => HistoryClose::Closed,
            cleanup::ClosedRun::Retained => HistoryClose::Retained,
        })
    }
}

fn euid() -> u32 {
    // SAFETY: geteuid has no preconditions and reads no pointers.
    unsafe { libc::geteuid() }
}

fn map_root_open(error: io::Error) -> Error {
    if matches!(
        error.raw_os_error(),
        Some(libc::ELOOP) | Some(libc::ENOTDIR)
    ) {
        Error::Refused(Refusal::RootKind)
    } else {
        Error::Io(error)
    }
}

/// Makes the directory `path` its owner's alone. Whatever already holds the
/// name is left as it is, for the caller to check.
pub(super) fn make_private_dir(path: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(fsb::DIR_MODE).create(path) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}

fn open_or_create_root(root: &Path) -> Result<File, Error> {
    make_private_dir(root)?;
    let root_dir = fsb::open_dir(root).map_err(map_root_open)?;
    validate_dir(&root_dir)?;
    Ok(root_dir)
}

fn open_existing_root(root: &Path) -> Result<Option<File>, Error> {
    let root_dir = match fsb::open_dir(root) {
        Ok(dir) => dir,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(map_root_open(error)),
    };
    validate_dir(&root_dir)?;
    Ok(Some(root_dir))
}

/// The one check of a directory here being ours alone: the root, by the codes
/// it is refused with, and each directory below it that cleanup opens.
fn validate_dir(dir: &File) -> Result<(), Error> {
    let meta = dir.metadata().map_err(Error::Io)?;
    if !meta.file_type().is_dir() {
        return Err(Error::Refused(Refusal::RootKind));
    }
    if meta.uid() != euid() {
        return Err(Error::Refused(Refusal::RootOwner));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(Error::Refused(Refusal::RootPrivate));
    }
    Ok(())
}

/// The one check of a file here being ours alone, by what it says of itself
/// open: a lock file, by the codes it is refused with, and each block that
/// cleanup removes.
fn validate_file(meta: &Metadata) -> Result<(), Error> {
    if !meta.file_type().is_file() {
        return Err(Error::Refused(Refusal::LockKind));
    }
    if meta.uid() != euid() {
        return Err(Error::Refused(Refusal::LockOwner));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(Error::Refused(Refusal::LockPrivate));
    }
    Ok(())
}

fn map_lock_open(error: io::Error) -> Error {
    if matches!(
        error.raw_os_error(),
        Some(libc::ELOOP) | Some(libc::EISDIR) | Some(libc::ENOTDIR)
    ) {
        Error::Refused(Refusal::LockKind)
    } else {
        Error::Io(error)
    }
}

fn open_startup_lock(root_dir: &File) -> Result<File, Error> {
    let flags = libc::O_RDWR | libc::O_CREAT | libc::O_NONBLOCK;
    let mut file = fsb::open_with(root_dir, OsStr::new(STARTUP_LOCK), flags, fsb::FILE_MODE)
        .map_err(map_lock_open)?;
    validate_file(&file.metadata()?)?;
    file.lock().map_err(Error::Io)?;
    let mut contents = Vec::new();
    file.read_to_end(&mut contents).map_err(Error::Io)?;
    if contents.is_empty() {
        file.write_all(ROOT_FORMAT).map_err(Error::Io)?;
        file.flush().map_err(Error::Io)?;
    } else if contents != ROOT_FORMAT {
        return Err(Error::Refused(Refusal::LockFormat));
    }
    Ok(file)
}

fn create_lock_file(dir: &File, id: &str) -> Result<File, Error> {
    let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL;
    let mut file = fsb::open_with(dir, OsStr::new(LOCK_FILE), flags, fsb::FILE_MODE)
        .map_err(map_lock_open)?;
    validate_file(&file.metadata()?)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Err(Error::Refused(Refusal::LockBusy))
        }
        Err(std::fs::TryLockError::Error(error)) => return Err(Error::Io(error)),
    }
    file.write_all(INSTANCE_FORMAT).map_err(Error::Io)?;
    file.write_all(id.as_bytes()).map_err(Error::Io)?;
    file.write_all(b"\n").map_err(Error::Io)?;
    file.flush().map_err(Error::Io)?;
    Ok(file)
}

fn stage_and_publish(root_dir: &File, root: &Path) -> Result<HistoryDir, Error> {
    let (id, staged_name) = loop {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let name = OsString::from(format!("{STAGING_PREFIX}{id}"));
        match fsb::make_dir_at(root_dir, &name, fsb::DIR_MODE) {
            Ok(()) => break (id, name),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(Error::Io(error)),
        }
    };
    let result = (|| -> Result<HistoryDir, Error> {
        let staged_dir = fsb::open_at(root_dir, &staged_name, libc::O_DIRECTORY)
            .map_err(Error::Io)?;
        let lock = create_lock_file(&staged_dir, &id)?;
        let published_name = OsString::from(format!("{RUN_PREFIX}{id}"));
        fsb::publish_at(root_dir, &staged_name, &published_name, Publish::Exclusive)
            .map_err(Error::Io)?;
        Ok(HistoryDir {
            path: root.join(&published_name),
            root: root.to_path_buf(),
            name: published_name,
            id,
            lock,
        })
    })();
    if result.is_err() {
        cleanup_staged(root_dir, &staged_name);
    }
    result
}

/// Remove only the staged directory this attempt created: its lock file if
/// present, then the empty directory itself.
fn cleanup_staged(root_dir: &File, staged_name: &OsStr) {
    if let Ok(staged_dir) = fsb::open_at(root_dir, staged_name, libc::O_DIRECTORY) {
        let _ = fsb::remove_at(&staged_dir, OsStr::new(LOCK_FILE), false);
    }
    let _ = fsb::remove_at(root_dir, staged_name, true);
}
