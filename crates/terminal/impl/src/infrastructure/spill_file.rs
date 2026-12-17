//! One prepared history block in its own file inside an isolated directory.
//! The directory keeps the registered records and their accounting; an
//! individual file performs only its own file I/O.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use keepdeck_vt::record::{self, Descriptor, PreparedSpill, ReadDone};
use keepdeck_vt::{ReadJob, Reserve};

mod write;
pub(crate) use write::WriteError;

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

/// One complete registered record: its file, active read holds, and whether
/// the last fragment has asked for removal.
struct Registered {
    file: Arc<SpillFile>,
    reads: usize,
    removing: bool,
}

/// One failed write's leftover file, kept only so an explicit removal can
/// retry its cleanup with the bytes actually written.
struct Leftover {
    path: PathBuf,
    bytes: u64,
}

/// A record in the registry: complete and readable, or a failed write's file
/// awaiting explicit removal only.
enum Record {
    Complete(Registered),
    Leftover(Leftover),
}

/// The owner's registry and accounting, kept in one shared state so a read
/// task can release its hold without borrowing the directory.
#[derive(Default)]
struct Registry {
    records: BTreeMap<FileKey, Record>,
    bytes: u64,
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
                entry.removing = true;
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
        let (removed, record_len) = match record {
            Record::Complete(entry) => (entry.file.remove(), entry.file.descriptor.record_len),
            Record::Leftover(leftover) => (fs::remove_file(&leftover.path), leftover.bytes),
        };
        match removed {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(Error::Io(error)),
        }
        self.records.remove(&key);
        self.bytes -= record_len;
        Ok(Removal::Removed)
    }

    fn insert_leftover(&mut self, key: FileKey, path: PathBuf, bytes: u64) {
        self.records.insert(key, Record::Leftover(Leftover { path, bytes }));
        self.bytes += bytes;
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
        let path = root.join(format!("session-{session}-generation-{generation}"));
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
            registry: Arc::new(Mutex::new(Registry::default())),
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
    /// once with its verified `record_len`. A failed write whose cleanup also
    /// fails leaves one registered leftover with its actual written bytes,
    /// available only for retry by `remove`.
    pub(crate) fn write(&mut self, prepared: &PreparedSpill<'_>) -> Result<(), WriteError> {
        let key = FileKey::from(prepared.reserve());
        if self.lock().records.contains_key(&key) {
            return Err(WriteError::Refused(Error::Io(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "spill record is already registered",
            ))));
        }
        match write::attempt(self, prepared) {
            write::Attempt::Written(file) => {
                let record_len = file.descriptor.record_len;
                let mut registry = self.lock();
                registry.records.insert(
                    key,
                    Record::Complete(Registered {
                        file: Arc::new(file),
                        reads: 0,
                        removing: false,
                    }),
                );
                registry.bytes += record_len;
                Ok(())
            }
            write::Attempt::Refused(error) => Err(WriteError::Refused(error)),
            write::Attempt::Cleaned(error) => Err(WriteError::Cleaned(error)),
            write::Attempt::Leftover {
                write,
                cleanup,
                path,
                bytes,
            } => {
                self.lock().insert_leftover(key, path, bytes);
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

    /// How many records are registered in this directory.
    pub(crate) fn files(&self) -> usize {
        self.lock().records.len()
    }

    /// How many record bytes the registered files occupy.
    pub(crate) fn bytes(&self) -> u64 {
        self.lock().bytes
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
pub(crate) struct SpillReadOutcome {
    pub(crate) read: Result<ReadDone, Error>,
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

    /// Runs the held file's I/O and independently returns its result and any
    /// deferred removal result; a read result or `ReadDone` is never lost
    /// when removal fails, and a failure after an error keeps both errors.
    pub(crate) fn read(mut self) -> SpillReadOutcome {
        let read = self.file.read(self.job);
        let removal = self.finish_hold();
        SpillReadOutcome { read, removal }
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

    /// Writes `prepared`'s sections into a new owner-only file in `dir` named
    /// after its record id.
    fn write(dir: &SpillDir, prepared: &PreparedSpill<'_>) -> Result<Self, Error> {
        match write::attempt(dir, prepared) {
            write::Attempt::Written(file) => Ok(file),
            write::Attempt::Refused(error) => Err(error),
            write::Attempt::Cleaned(error) => Err(Error::Io(error)),
            write::Attempt::Leftover { write, .. } => Err(Error::Io(write)),
        }
    }

    /// Reopens the file and reads its size-bounded sections back into a
    /// record for `job`.
    fn read(&self, job: ReadJob) -> Result<ReadDone, Error> {
        self.check_job(job)?;
        let mut file = File::open(&self.path)?;
        let size = file.metadata()?.len();
        if size != self.descriptor.record_len {
            return Err(Error::Record(record::Error::Size));
        }
        checked_record_len(&self.descriptor, self.geometry_len)?;
        let body_len = usize::try_from(self.descriptor.packed_len)
            .expect("the checked record length has a body length");

        let mut prefix = [0u8; record::PREFIX_LEN];
        file.read_exact(&mut prefix)?;
        let mut geometry = vec![0u8; self.geometry_len];
        file.read_exact(&mut geometry)?;
        let mut body = vec![0u8; body_len];
        file.read_exact(&mut body)?;

        Ok(record::load(job, &prefix, &geometry, &body)?)
    }

    /// Removes this record's file, keeping the path and descriptor available
    /// to the owner if the removal fails.
    fn remove(&self) -> io::Result<()> {
        fs::remove_file(&self.path)
    }
}

#[cfg(test)]
mod tests;
