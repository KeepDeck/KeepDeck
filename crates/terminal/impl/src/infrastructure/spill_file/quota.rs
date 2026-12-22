//! The one owner of the instance's spill-space accounting: committed record
//! bytes, unfinished reservations, the instance quota and the free-space
//! floor checked before a file is opened. File I/O stays in the worker; a
//! reservation is released exactly once on drop, failure or confirmation of
//! file removal.

#[cfg(unix)]
use std::ffi::CString;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;

#[cfg(all(unix, feature = "bench-window"))]
use super::cost;

/// Initial total spill bytes allowed for one application instance.
pub(crate) const INITIAL_QUOTA_BYTES: u64 = 1024 * 1024 * 1024;
/// Initial minimum filesystem free space required after a spill write.
pub(crate) const INITIAL_FREE_AFTER_WRITE: u64 = 1024 * 1024 * 1024;

/// Why a write reservation could not be granted.
#[derive(Debug)]
pub(crate) enum ReserveError {
    /// The instance quota cannot fit this record: `missing` bytes of it must
    /// be freed first.
    Quota { missing: u64 },
    /// The filesystem's free space is `missing` bytes short of this record,
    /// the unfinished reservations and the floor kept after them.
    NoSpace { missing: u64 },
    /// Reading the filesystem's available space failed.
    FreeSpace(io::Error),
}

#[derive(Default)]
struct State {
    used: u64,
    reserved: u64,
}

/// Shared accounting for one application instance's spill storage.
pub(crate) struct Quota {
    limit: u64,
    min_free: u64,
    available: Box<dyn Fn(&Path) -> io::Result<u64> + Send + Sync>,
    state: Mutex<State>,
}

impl Default for Quota {
    fn default() -> Self {
        Self::new(INITIAL_QUOTA_BYTES, INITIAL_FREE_AFTER_WRITE)
    }
}

impl Quota {
    pub(crate) fn new(limit: u64, min_free: u64) -> Self {
        Self::with_available(limit, min_free, available_space)
    }

    /// Constructs a quota with an explicit free-space probe, for bounded
    /// checks against the same accounting rules.
    pub(crate) fn with_available(
        limit: u64,
        min_free: u64,
        available: impl Fn(&Path) -> io::Result<u64> + Send + Sync + 'static,
    ) -> Self {
        Self {
            limit,
            min_free,
            available: Box::new(available),
            state: Mutex::new(State::default()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reserves `bytes` before the worker opens a record file. The quota
    /// check and the free-space check (including already unfinished
    /// reservations and the post-write floor) are made without holding the
    /// quota lock during the filesystem probe.
    pub(crate) fn reserve(
        self: &Arc<Self>,
        bytes: u64,
        path: &Path,
    ) -> Result<Reservation, ReserveError> {
        let reserved_before = {
            let state = self.lock();
            self.fits(&state, bytes)?;
            state.reserved
        };
        let free = (self.available.as_ref())(path).map_err(ReserveError::FreeSpace)?;
        let required = u128::from(reserved_before) + u128::from(bytes) + u128::from(self.min_free);
        if let Some(missing) = lacking(required, free) {
            return Err(ReserveError::NoSpace { missing });
        }
        let mut state = self.lock();
        self.fits(&state, bytes)?;
        state.reserved += bytes;
        Ok(Reservation {
            quota: Arc::clone(self),
            bytes,
            active: true,
        })
    }

    /// Whether `bytes` more fit the quota beside what is on the disk and
    /// reserved, and what is missing when they do not.
    fn fits(&self, state: &State, bytes: u64) -> Result<(), ReserveError> {
        match self.lacks(state, bytes) {
            None => Ok(()),
            Some(missing) => Err(ReserveError::Quota { missing }),
        }
    }

    /// What the quota lacks to fit `bytes` more, if they do not fit: more
    /// than all it holds for a record too large for an empty one.
    fn lacks(&self, state: &State, bytes: u64) -> Option<u64> {
        let charged = u128::from(state.used) + u128::from(state.reserved) + u128::from(bytes);
        lacking(charged, self.limit)
    }

    /// What the quota lacks now to fit `bytes` more, 0 when they fit: as a
    /// reservation counts it, but the disk is not asked and nothing is
    /// reserved, so another may take the room next.
    pub(crate) fn missing(&self, bytes: u64) -> u64 {
        self.lacks(&self.lock(), bytes).unwrap_or(0)
    }

    fn settle(&self, reserved: u64, actual: u64) {
        let actual = actual.min(reserved);
        let mut state = self.lock();
        state.reserved = state.reserved.checked_sub(reserved).unwrap_or(0);
        let used = state.used.checked_add(actual).unwrap_or(state.used);
        state.used = used;
    }

    fn release_reserved(&self, reserved: u64) {
        let mut state = self.lock();
        state.reserved = state.reserved.checked_sub(reserved).unwrap_or(0);
    }

    /// Releases committed bytes only after the record's file has actually
    /// been removed (or confirmed absent). Each record calls this once.
    pub(crate) fn release_used(&self, bytes: u64) {
        let mut state = self.lock();
        if let Some(used) = state.used.checked_sub(bytes) {
            state.used = used;
        }
    }

    /// Committed bytes currently accounted to the instance.
    pub(crate) fn used_bytes(&self) -> u64 {
        self.lock().used
    }

    /// Unfinished write reservations currently accounted to the instance.
    #[allow(dead_code)]
    pub(crate) fn reserved_bytes(&self) -> u64 {
        self.lock().reserved
    }
}

/// A non-cloneable reservation for one write attempt. Dropping it without
/// settling releases only the unfinished reservation; `commit` replaces it
/// with the actual bytes that remain on disk.
pub(crate) struct Reservation {
    quota: Arc<Quota>,
    bytes: u64,
    active: bool,
}

impl Reservation {
    pub(crate) fn commit(mut self, actual: u64) {
        self.active = false;
        self.quota.settle(self.bytes, actual);
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            self.quota.release_reserved(self.bytes);
        }
    }
}

/// How much `room` lacks for `needed`; none when it is enough.
fn lacking(needed: u128, room: u64) -> Option<u64> {
    match needed.saturating_sub(u128::from(room)) {
        0 => None,
        missing => Some(u64::try_from(missing).unwrap_or(u64::MAX)),
    }
}

/// Available bytes on the filesystem containing `path`, without following
/// any policy about which sessions should be oldest.
#[cfg(unix)]
pub(crate) fn available_space(path: &Path) -> io::Result<u64> {
    #[cfg(feature = "bench-window")]
    let _asking = cost::begin(cost::FileOp::FreeSpace);
    let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "path contains a NUL byte")
    })?;
    let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::statvfs(name.as_ptr(), &mut stats) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let block = if stats.f_frsize != 0 {
        stats.f_frsize
    } else {
        stats.f_bsize
    };
    let blocks = u64::try_from(stats.f_bavail).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidData, "free block count does not fit")
    })?;
    let size = u64::try_from(block).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidData, "filesystem block size does not fit")
    })?;
    blocks.checked_mul(size).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "available space does not fit u64")
    })
}

#[cfg(not(unix))]
pub(crate) fn available_space(_: &Path) -> io::Result<u64> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "filesystem free space query is unavailable",
    ))
}
