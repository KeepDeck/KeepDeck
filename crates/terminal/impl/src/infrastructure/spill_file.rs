//! One prepared history block in its own file inside an isolated directory.
//! The directory keeps the registered records and their accounting; an
//! individual file performs only its own file I/O.
//!
//! Each record is counted once from its registration to its removal: its
//! length, which the quota goes by, and apart from it the room its file takes
//! on the disk, read from the file's metadata once it is written. A record
//! asked to go, or a failed write's leftover, counts until its file is gone:
//! as held while a read keeps it, as stuck once removing it failed (a
//! leftover is stuck from the start), each record in one of the two at a
//! time. What was reserved for a write and not written counts nowhere here.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::ops::Bound::{Excluded, Unbounded};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use keepdeck_vt::record::{self, Descriptor, PreparedSpill, ReadDone};
use serde::Serialize;
use ts_rs::TS;
use keepdeck_vt::{ReadJob, Reserve};

#[cfg(feature = "bench-window")]
pub(crate) mod cost;
mod quota;
mod read;
mod segment;
#[cfg(feature = "bench-window")]
pub(crate) mod trial;
mod write;
pub(crate) use quota::Quota;
pub(crate) use write::WriteError;

use quota::{ReserveError, Reservation};

#[derive(Debug)]
pub(crate) enum Error {
    Io(io::Error),
    Record(record::Error),
    WrongReserve,
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<record::Error> for Error {
    fn from(error: record::Error) -> Self {
        Self::Record(error)
    }
}

/// The key of one registered record: the full session, generation and id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FileKey {
    session: u64,
    generation: u64,
    id: u64,
}

impl From<Reserve> for FileKey {
    fn from(reserve: Reserve) -> Self {
        Self {
            session: reserve.session,
            generation: reserve.generation,
            id: reserve.id,
        }
    }
}

/// The canonical directory name of one session generation.
fn session_dir_name(session: u64, generation: u64) -> String {
    format!("session-{session}-generation-{generation}")
}

/// Whether `name` is exactly the canonical directory name of a session
/// generation.
pub fn is_session_dir_name(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let Some(rest) = name.strip_prefix("session-") else {
        return false;
    };
    let Some((session, generation)) = rest.split_once("-generation-") else {
        return false;
    };
    let (Ok(session), Ok(generation)) = (session.parse::<u64>(), generation.parse::<u64>()) else {
        return false;
    };
    session_dir_name(session, generation) == name
}

/// The canonical file name of one stored block record.
fn block_file_name(id: u64) -> String {
    format!("block-{id}")
}

/// Whether `name` is exactly the canonical file name of a stored block
/// record.
pub fn is_block_file_name(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let Some(id) = name.strip_prefix("block-") else {
        return false;
    };
    let Ok(id) = id.parse::<u64>() else {
        return false;
    };
    block_file_name(id) == name
}

/// Whether a release or removal request left a record in place or completed
/// its file removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Removal {
    /// No removal had been requested for the record.
    NotRequested,
    /// Removal was requested but reads still hold the record.
    Deferred,
    /// The file and its accounting entry are gone (including `NotFound`).
    Removed,
}

/// The lifecycle of one SpillDir. Once closing starts it never accepts new
/// writes or reads again, and Closed performs no further path operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lifecycle {
    Open,
    Closing,
    Closed,
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self::Open
    }
}

/// The outcome of one explicit close attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseOutcome {
    /// All records and the session directory are gone.
    Closed,
    /// At least one read hold still keeps a record in place.
    Held,
}

/// One complete registered record: its file, active read holds, whether
/// the last fragment has asked for removal and whether removing its file
/// failed, and the room its file takes.
struct Registered {
    file: Arc<SpillFile>,
    reads: usize,
    removing: bool,
    failed: bool,
    allocated: Option<u64>,
}

/// One failed write's leftover file, kept only so an explicit removal can
/// retry its cleanup with the bytes actually written, and the room it takes.
struct Leftover {
    path: PathBuf,
    bytes: u64,
    allocated: Option<u64>,
}

/// A record in the registry: complete and readable, or a failed write's file
/// awaiting explicit removal only.
enum Record {
    Complete(Registered),
    Leftover(Leftover),
}

impl Record {
    /// Its bytes as written.
    fn len(&self) -> u64 {
        match self {
            Record::Complete(entry) => entry.file.descriptor.record_len,
            Record::Leftover(leftover) => leftover.bytes,
        }
    }

    /// Its file, which a segment's records share.
    #[cfg(feature = "bench-window")]
    fn path(&self) -> &Path {
        match self {
            Record::Complete(entry) => &entry.file.path,
            Record::Leftover(leftover) => &leftover.path,
        }
    }

    /// The room its file takes on the disk, if that is known.
    fn allocated(&self) -> Option<u64> {
        match self {
            Record::Complete(entry) => entry.allocated,
            Record::Leftover(leftover) => leftover.allocated,
        }
    }

    /// Why its file, which is to go, is still here: none while it is not to
    /// go.
    fn pending(&self) -> Option<Pending> {
        match self {
            Record::Complete(entry) if !entry.removing => None,
            Record::Complete(entry) if entry.failed => Some(Pending::Stuck),
            Record::Complete(_) => Some(Pending::Held),
            Record::Leftover(_) => Some(Pending::Stuck),
        }
    }
}

/// Why a file that is to go is still on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    /// Its removal waits for the reads that hold it.
    Held,
    /// Removing it failed: a failed write's leftover, or a removal that
    /// could not delete the file.
    Stuck,
}

/// What history files take, as their registries count them. Counts go to
/// the page as plain numbers: no count of bytes nears 2^53.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Usage {
    /// How many files.
    pub files: usize,
    /// Their bytes as written.
    #[ts(type = "number")]
    pub bytes: u64,
    /// Of those, the bytes of files that are to go and are not gone yet: the
    /// sum of `held` and `stuck`.
    #[ts(type = "number")]
    pub pending: u64,
    /// Of `pending`, those whose removal waits for a read.
    #[ts(type = "number")]
    pub held: u64,
    /// Of `pending`, those whose removal failed.
    #[ts(type = "number")]
    pub stuck: u64,
    /// The room they take on the disk; none while that of one is unknown.
    #[ts(type = "number | null")]
    pub allocated: Option<u64>,
}

impl Default for Usage {
    /// No file, which takes no room.
    fn default() -> Self {
        Self {
            files: 0,
            bytes: 0,
            pending: 0,
            held: 0,
            stuck: 0,
            allocated: Some(0),
        }
    }
}

impl Usage {
    /// What these files and `other` take together: the room unknown when that
    /// of either is.
    pub fn add(self, other: Usage) -> Usage {
        Usage {
            files: self.files.saturating_add(other.files),
            bytes: self.bytes.saturating_add(other.bytes),
            pending: self.pending.saturating_add(other.pending),
            held: self.held.saturating_add(other.held),
            stuck: self.stuck.saturating_add(other.stuck),
            allocated: self
                .allocated
                .zip(other.allocated)
                .map(|(one, two)| one.saturating_add(two)),
        }
    }
}

/// The owner's registry and accounting, kept in one shared state so a read
/// task can release its hold without borrowing the directory.
#[derive(Default)]
struct Registry {
    records: BTreeMap<FileKey, Record>,
    bytes: u64,
    /// Of `bytes`, those of the records whose removal waits for a read.
    held: u64,
    /// Of `bytes`, those of the records whose removal failed.
    stuck: u64,
    /// The room taken by the records it is known of.
    allocated: u64,
    /// How many records take room unknown.
    unmeasured: usize,
    /// The keys of the failed writes' leftovers among `records`, so a retry
    /// of their cleanup looks at them alone.
    leftovers: BTreeSet<FileKey>,
    lifecycle: Lifecycle,
    quota: Option<Arc<Quota>>,
    /// The files its records share, in a directory created for the trial.
    #[cfg(feature = "bench-window")]
    segments: Option<trial::Segments>,
}

enum ReadRelease {
    NotRequested,
    Deferred,
    Due,
}

impl Registry {
    fn release_read(&mut self, key: FileKey) -> ReadRelease {
        let Some(Record::Complete(entry)) = self.records.get_mut(&key) else {
            return ReadRelease::NotRequested;
        };
        entry.reads = entry.reads.saturating_sub(1);
        if !entry.removing {
            ReadRelease::NotRequested
        } else if entry.reads > 0 {
            ReadRelease::Deferred
        } else {
            ReadRelease::Due
        }
    }

    fn request_remove(&mut self, key: FileKey) -> Result<Removal, Error> {
        let should_remove = match self.records.get_mut(&key) {
            Some(Record::Complete(entry)) => {
                if !entry.removing {
                    entry.removing = true;
                    self.held += entry.file.descriptor.record_len;
                }
                entry.reads == 0
            }
            Some(Record::Leftover(_)) => true,
            None => return Err(Error::Record(record::Error::WrongRecord)),
        };
        if should_remove {
            self.remove_record(key)
        } else {
            Ok(Removal::Deferred)
        }
    }

    fn finish_removal(&mut self, key: FileKey) -> Result<Removal, Error> {
        let Some(record) = self.records.get(&key) else {
            return Ok(Removal::NotRequested);
        };
        match record {
            Record::Complete(entry) => {
                if !entry.removing {
                    return Ok(Removal::NotRequested);
                }
                if entry.reads > 0 {
                    return Ok(Removal::Deferred);
                }
            }
            Record::Leftover(_) => return Ok(Removal::NotRequested),
        }
        self.remove_record(key)
    }

    fn remove_record(&mut self, key: FileKey) -> Result<Removal, Error> {
        let Some(record) = self.records.get(&key) else {
            return Ok(Removal::NotRequested);
        };
        // The bytes that go with its file; none where others keep the file.
        #[cfg(not(feature = "bench-window"))]
        let freed = Some(record.len());
        #[cfg(feature = "bench-window")]
        let freed = match &mut self.segments {
            Some(segments) => segments.freed_with(record.path()),
            None => Some(record.len()),
        };
        if freed.is_some() {
            #[cfg(feature = "bench-window")]
            let removing = cost::begin(cost::FileOp::Remove);
            let removed = match record {
                Record::Complete(entry) => entry.file.remove(),
                Record::Leftover(leftover) => fs::remove_file(&leftover.path),
            };
            #[cfg(feature = "bench-window")]
            drop(removing);
            match removed {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    #[cfg(feature = "bench-window")]
                    trial::not_removed(&error);
                    if let Some(Record::Complete(entry)) = self.records.get_mut(&key) {
                        if entry.removing && !entry.failed {
                            entry.failed = true;
                            let record_len = entry.file.descriptor.record_len;
                            self.held -= record_len;
                            self.stuck += record_len;
                        }
                    }
                    return Err(Error::Io(error));
                }
            }
        }
        let Some(record) = self.records.remove(&key) else {
            return Ok(Removal::NotRequested);
        };
        #[cfg(feature = "bench-window")]
        {
            cost::record_removed();
            if let Some(segments) = &mut self.segments {
                segments.let_go(record.path());
            }
        }
        let record_len = record.len();
        if matches!(record, Record::Leftover(_)) {
            self.leftovers.remove(&key);
        }
        match record.pending() {
            Some(Pending::Held) => self.held -= record_len,
            Some(Pending::Stuck) => self.stuck -= record_len,
            None => {}
        }
        match record.allocated() {
            Some(allocated) => self.allocated -= allocated,
            None => self.unmeasured -= 1,
        }
        if let Some(freed) = freed {
            self.bytes -= freed;
            if let Some(quota) = &self.quota {
                quota.release_used(freed);
            }
        }
        Ok(Removal::Removed)
    }

    /// `record` registered at `key` and counted once.
    fn insert(&mut self, key: FileKey, record: Record) {
        self.bytes += record.len();
        match record.pending() {
            Some(Pending::Held) => self.held += record.len(),
            Some(Pending::Stuck) => self.stuck += record.len(),
            None => {}
        }
        match record.allocated() {
            Some(allocated) => self.allocated += allocated,
            None => self.unmeasured += 1,
        }
        if matches!(record, Record::Leftover(_)) {
            self.leftovers.insert(key);
        }
        self.records.insert(key, record);
    }
}

/// The room the file at `path` takes on the disk, as its metadata tells it
/// now: none when that cannot be read, or the file plainly is not laid out
/// yet, its bytes in no block. A file the disk compresses may take less than
/// its length.
fn allocated(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        #[cfg(feature = "bench-window")]
        let _reading = cost::begin(cost::FileOp::Metadata);
        let metadata = fs::metadata(path).ok()?;
        if metadata.blocks() == 0 && metadata.len() > 0 {
            return None;
        }
        metadata.blocks().checked_mul(512)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// The directory of one session generation, created under the caller's root.
///
/// It is the one owner of its registered files: a successful write registers
/// the record once with its verified `record_len`, a read task takes a hold
/// on one file by the actual reserve of its job, and removal waits for the
/// last hold to finish before unregistering and deleting the file.
pub(crate) struct SpillDir {
    path: PathBuf,
    session: u64,
    generation: u64,
    registry: Arc<Mutex<Registry>>,
}

impl SpillDir {
    /// Creates the directory for `session` and `generation`, refusing an
    /// existing one.
    pub(crate) fn create(root: &Path, session: u64, generation: u64) -> Result<Self, Error> {
        Self::create_inner(root, session, generation, None)
    }

    /// Creates the directory tied to the instance's shared space quota.
    pub(crate) fn create_with_quota(
        root: &Path,
        session: u64,
        generation: u64,
        quota: Arc<Quota>,
    ) -> Result<Self, Error> {
        Self::create_inner(root, session, generation, Some(quota))
    }

    fn create_inner(
        root: &Path,
        session: u64,
        generation: u64,
        quota: Option<Arc<Quota>>,
    ) -> Result<Self, Error> {
        let path = root.join(session_dir_name(session, generation));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path)?;
        Ok(Self {
            path,
            session,
            generation,
            registry: Arc::new(Mutex::new(Registry {
                quota,
                ..Registry::default()
            })),
        })
    }

    fn accepts(&self, reserve: Reserve) -> bool {
        same_pair(self.session, self.generation, reserve)
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Writes `prepared`'s record through this owner and registers it exactly
    /// once with its verified `record_len`. Before opening the file, a quota
    /// owner (when present) reserves its exact record length against both the
    /// instance quota and the free-space floor. A failed write whose cleanup
    /// also fails leaves one registered leftover with its actual written bytes,
    /// replacing the reservation and remaining accounted until removed.
    pub(crate) fn write(&mut self, prepared: &PreparedSpill<'_>) -> Result<(), WriteError> {
        let key = FileKey::from(prepared.reserve());
        let quota = {
            let registry = self.lock();
            if registry.lifecycle != Lifecycle::Open {
                return Err(WriteError::Closed);
            }
            if registry.records.contains_key(&key) {
                return Err(WriteError::Refused(Error::Io(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "spill record is already registered",
                ))));
            }
            registry.quota.clone()
        };
        if !self.accepts(prepared.reserve()) {
            return Err(WriteError::Refused(Error::WrongReserve));
        }
        let record = write::measure(prepared).map_err(WriteError::Refused)?;
        let reservation: Option<Reservation> = match quota {
            Some(quota) => match quota.reserve(record.record_len(), &self.path) {
                Ok(reservation) => Some(reservation),
                Err(ReserveError::Quota { missing }) => {
                    return Err(WriteError::Quota {
                        needed: record.record_len(),
                        missing,
                    })
                }
                Err(ReserveError::NoSpace { missing }) => {
                    return Err(WriteError::NoSpace { missing })
                }
                Err(ReserveError::FreeSpace(error)) => return Err(WriteError::FreeSpace(error)),
            },
            None => None,
        };
        #[cfg(feature = "bench-window")]
        if let Some(attempt) = self.append(&record) {
            return self.settle(key, reservation, attempt);
        }
        let attempt = write::attempt(self, &record);
        self.settle(key, reservation, attempt)
    }

    /// The room taken by the file just written at `path`, if that is known.
    fn room(&self, path: &Path) -> Option<u64> {
        let room = allocated(path);
        // A segment's is no one record's, and would count with each of them.
        #[cfg(feature = "bench-window")]
        let room = room.filter(|_| self.lock().segments.is_none());
        room
    }

    /// Accounts for what `attempt` to write the record of `key` left on the
    /// disk, in place of what was reserved for it: the whole record, nothing,
    /// or a leftover with the bytes that reached it.
    fn settle(
        &self,
        key: FileKey,
        reservation: Option<Reservation>,
        attempt: write::Attempt,
    ) -> Result<(), WriteError> {
        match attempt {
            write::Attempt::Written(file) => {
                let record_len = file.descriptor.record_len;
                if let Some(reservation) = reservation {
                    reservation.commit(record_len);
                }
                let allocated = self.room(&file.path);
                self.lock().insert(
                    key,
                    Record::Complete(Registered {
                        file: Arc::new(file),
                        reads: 0,
                        removing: false,
                        failed: false,
                        allocated,
                    }),
                );
                Ok(())
            }
            write::Attempt::Refused(error) => {
                drop(reservation);
                Err(WriteError::Refused(error))
            }
            write::Attempt::Cleaned(error) => {
                drop(reservation);
                Err(WriteError::Cleaned(error))
            }
            write::Attempt::Leftover {
                write,
                cleanup,
                path,
                bytes,
            } => {
                if let Some(reservation) = reservation {
                    reservation.commit(bytes);
                }
                let allocated = self.room(&path);
                self.lock().insert(
                    key,
                    Record::Leftover(Leftover {
                        path,
                        bytes,
                        allocated,
                    }),
                );
                Err(WriteError::Leftover {
                    write,
                    cleanup,
                    bytes,
                })
            }
        }
    }

    /// Finds the registered file for `reserve`'s full identity without
    /// taking a read hold.
    pub(crate) fn find(&self, reserve: Reserve) -> Option<Arc<SpillFile>> {
        match self.lock().records.get(&FileKey::from(reserve)) {
            Some(Record::Complete(entry)) => Some(Arc::clone(&entry.file)),
            _ => None,
        }
    }

    /// Takes a private read task holding the file for `job`'s actual reserve
    /// after all checks; the task does not borrow the directory during I/O.
    pub(crate) fn take_read(&self, job: ReadJob) -> Result<SpillRead, Error> {
        let reserve = job.reserve();
        if !self.accepts(reserve) {
            return Err(Error::WrongReserve);
        }
        let key = FileKey::from(reserve);
        let mut registry = self.lock();
        if registry.lifecycle != Lifecycle::Open {
            return Err(Error::Io(io::Error::new(
                io::ErrorKind::NotConnected,
                "spill session is not open",
            )));
        }
        let Some(Record::Complete(entry)) = registry.records.get_mut(&key) else {
            return Err(Error::Record(record::Error::WrongRecord));
        };
        entry.file.check_job(job)?;
        if entry.removing {
            return Err(Error::Record(record::Error::WrongRecord));
        }
        entry.reads += 1;
        let file = Arc::clone(&entry.file);
        drop(registry);
        Ok(SpillRead {
            file,
            job,
            hold: Some(ReadHold {
                key,
                owner: Arc::downgrade(&self.registry),
            }),
        })
    }

    /// Reads `job` through one temporary hold; kept as the same single read
    /// path and returning the independent read and removal outcomes.
    pub(crate) fn read(&self, job: ReadJob) -> SpillReadOutcome {
        match self.take_read(job) {
            Ok(task) => task.read(),
            Err(error) => SpillReadOutcome {
                read: Err(error),
                removal: Ok(Removal::NotRequested),
            },
        }
    }

    /// Signals that the record's last fragment is gone. With no active read
    /// tasks the file is removed now by the step 1 rules; otherwise removal
    /// waits for the actual completion of the last held read task.
    pub(crate) fn remove(&mut self, reserve: Reserve) -> Result<Removal, Error> {
        if !self.accepts(reserve) {
            return Err(Error::WrongReserve);
        }
        self.lock().request_remove(FileKey::from(reserve))
    }

    /// Irreversibly stops new writes and reads, marks every record for
    /// removal, removes the unheld ones through the existing removal path,
    /// and removes this session's empty directory once no records remain.
    /// An error leaves the directory closable for another explicit attempt;
    /// a closed directory never touches its path again.
    pub(crate) fn close(&mut self) -> Result<CloseOutcome, Error> {
        {
            let mut registry = self.lock();
            match registry.lifecycle {
                Lifecycle::Closed => return Ok(CloseOutcome::Closed),
                Lifecycle::Open => registry.lifecycle = Lifecycle::Closing,
                Lifecycle::Closing => {}
            }
            #[cfg(feature = "bench-window")]
            if let Some(segments) = &mut registry.segments {
                segments.close_active();
            }
        }

        let mut first_error: Option<Error> = None;
        let mut cursor: Option<FileKey> = None;
        loop {
            let found = {
                let mut registry = self.lock();
                let next = match cursor {
                    None => registry.records.keys().next().copied(),
                    Some(after) => registry
                        .records
                        .range((Excluded(after), Unbounded))
                        .next()
                        .map(|(key, _)| *key),
                };
                next.map(|key| (key, registry.request_remove(key)))
            };
            let Some((key, result)) = found else {
                break;
            };
            cursor = Some(key);
            if let Err(error) = result {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }

        if let Some(error) = first_error {
            return Err(error);
        }
        if !self.lock().records.is_empty() {
            return Ok(CloseOutcome::Held);
        }
        match fs::remove_dir(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                #[cfg(feature = "bench-window")]
                trial::not_removed(&error);
                return Err(Error::Io(error));
            }
        }
        self.lock().lifecycle = Lifecycle::Closed;
        Ok(CloseOutcome::Closed)
    }

    /// How many records are registered in this directory.
    pub(crate) fn files(&self) -> usize {
        self.lock().records.len()
    }

    /// How many record bytes the registered files occupy.
    pub(crate) fn bytes(&self) -> u64 {
        self.lock().bytes
    }

    /// What the registered files take, from the counts kept: no file is
    /// looked at.
    pub(crate) fn usage(&self) -> Usage {
        let registry = self.lock();
        Usage {
            files: registry.records.len(),
            bytes: registry.bytes,
            pending: registry.held + registry.stuck,
            held: registry.held,
            stuck: registry.stuck,
            allocated: (registry.unmeasured == 0).then_some(registry.allocated),
        }
    }

    /// The full Reserves of the failed writes' leftovers still registered,
    /// from their own index: no other record and no file is looked at.
    pub(crate) fn leftovers(&self) -> Vec<Reserve> {
        self.lock()
            .leftovers
            .iter()
            .map(|key| Reserve {
                session: key.session,
                generation: key.generation,
                id: key.id,
            })
            .collect()
    }

    /// Whether any complete record still has an active read hold.
    pub(crate) fn has_holds(&self) -> bool {
        self.lock()
            .records
            .values()
            .any(|record| matches!(record, Record::Complete(entry) if entry.reads > 0))
    }
}

/// A memory-only read hold: releasing it removes the record's active read
/// exactly once and never performs file I/O.
struct ReadHold {
    key: FileKey,
    owner: Weak<Mutex<Registry>>,
}

impl ReadHold {
    fn release(self) -> ReadRelease {
        let Some(owner) = self.owner.upgrade() else {
            return ReadRelease::NotRequested;
        };
        let mut registry = owner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        registry.release_read(self.key)
    }

    fn finish(self) -> Result<Removal, Error> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(Removal::NotRequested);
        };
        let mut registry = owner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match registry.release_read(self.key) {
            ReadRelease::NotRequested => Ok(Removal::NotRequested),
            ReadRelease::Deferred => Ok(Removal::Deferred),
            ReadRelease::Due => registry.finish_removal(self.key),
        }
    }
}

/// The independent results of an explicit read task completion.
pub(crate) struct SpillReadOutcome<T = ReadDone> {
    pub(crate) read: Result<T, Error>,
    pub(crate) removal: Result<Removal, Error>,
}

/// A closed, non-cloneable read task holding one file and its original job.
/// It borrows no directory; consuming it with `read` or `cancel` releases
/// the hold and tries any deferred removal, while dropping it only releases
/// the memory hold.
pub(crate) struct SpillRead {
    file: Arc<SpillFile>,
    job: ReadJob,
    hold: Option<ReadHold>,
}

impl SpillRead {
    fn finish_hold(&mut self) -> Result<Removal, Error> {
        let Some(hold) = self.hold.take() else {
            return Ok(Removal::NotRequested);
        };
        hold.finish()
    }

    fn finish<T>(&mut self, read: Result<T, Error>) -> SpillReadOutcome<T> {
        let removal = self.finish_hold();
        SpillReadOutcome { read, removal }
    }

    /// Runs the held file's I/O and independently returns its result and any
    /// deferred removal result; a read result or `ReadDone` is never lost
    /// when removal fails, and a failure after an error keeps both errors.
    pub(crate) fn read(mut self) -> SpillReadOutcome {
        let read = self.file.read(self.job);
        self.finish(read)
    }

    /// Reads only the verified prefix and geometry from the held file,
    /// without reading or unpacking the body, and independently releases the
    /// hold with any deferred removal outcome.
    pub(crate) fn read_geometry(mut self) -> SpillReadOutcome<record::GeometryDone> {
        let read = self.file.read_geometry(self.job);
        self.finish(read)
    }

    /// Cancels a task before its I/O starts, releases its hold without
    /// opening the file, and returns any deferred removal outcome.
    pub(crate) fn cancel(mut self) -> Result<Removal, Error> {
        self.finish_hold()
    }
}

impl Drop for SpillRead {
    fn drop(&mut self) {
        if let Some(hold) = self.hold.take() {
            let _ = hold.release();
        }
    }
}

fn same_pair(session: u64, generation: u64, reserve: Reserve) -> bool {
    reserve.session == session && reserve.generation == generation
}

fn checked_record_len(descriptor: &Descriptor, geometry_len: usize) -> Result<u64, Error> {
    let body_len =
        usize::try_from(descriptor.packed_len).map_err(|_| Error::Record(record::Error::Size))?;
    let total = record::PREFIX_LEN
        .checked_add(geometry_len)
        .and_then(|len| len.checked_add(body_len))
        .ok_or(Error::Record(record::Error::Size))?;
    if u64::try_from(total).ok() != Some(descriptor.record_len) {
        return Err(Error::Record(record::Error::Size));
    }
    Ok(descriptor.record_len)
}

/// One record file: its path and the trusted details needed to read it.
pub(crate) struct SpillFile {
    path: PathBuf,
    reserve: Reserve,
    descriptor: Descriptor,
    geometry_len: usize,
    /// Where it lies in a segment; none in a file of its own.
    #[cfg(feature = "bench-window")]
    at: Option<read::Address>,
}

impl SpillFile {
    fn check_job(&self, job: ReadJob) -> Result<(), Error> {
        if !same_pair(self.reserve.session, self.reserve.generation, job.reserve()) {
            return Err(Error::WrongReserve);
        }
        if job.reserve() != self.reserve || job.descriptor() != self.descriptor {
            return Err(Error::Record(record::Error::WrongRecord));
        }
        Ok(())
    }

    /// Reopens the file and reads its size-bounded sections back into a
    /// record for `job`.
    fn read(&self, job: ReadJob) -> Result<ReadDone, Error> {
        read::full(self, job)
    }

    /// Reads only the verified prefix and geometry, leaving the body unread
    /// and unverified.
    fn read_geometry(&self, job: ReadJob) -> Result<record::GeometryDone, Error> {
        read::geometry(self, job)
    }

    /// Removes this record's file, keeping the path and descriptor available
    /// to the owner if the removal fails.
    fn remove(&self) -> io::Result<()> {
        fs::remove_file(&self.path)
    }
}

#[cfg(test)]
pub(crate) mod tests;
