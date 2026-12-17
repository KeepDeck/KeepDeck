//! One prepared history block in its own file inside an isolated directory.
//! The directory keeps the registered records and their accounting; an
//! individual file performs only its own file I/O.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use keepdeck_vt::record::{self, Descriptor, PreparedSpill, ReadDone};
use keepdeck_vt::{ReadJob, Reserve};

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

/// One registered record: its file, active read tasks, and whether the last
/// fragment has asked for removal.
struct Registered {
    file: Arc<SpillFile>,
    reads: usize,
    removing: bool,
}

/// The owner's registry and accounting, kept in one shared state so a read
/// task can release its hold without borrowing the directory.
#[derive(Default)]
struct Registry {
    records: BTreeMap<FileKey, Registered>,
    bytes: u64,
}

impl Registry {
    fn release_read(&mut self, key: FileKey) -> Result<(), Error> {
        let should_remove = match self.records.get_mut(&key) {
            Some(entry) => {
                debug_assert!(entry.reads > 0, "a read hold was registered");
                entry.reads -= 1;
                entry.reads == 0 && entry.removing
            }
            None => false,
        };
        if should_remove {
            self.remove_record(key)?;
        }
        Ok(())
    }

    fn request_remove(&mut self, key: FileKey) -> Result<(), Error> {
        let should_remove = match self.records.get_mut(&key) {
            Some(entry) => {
                entry.removing = true;
                entry.reads == 0
            }
            None => return Err(Error::Record(record::Error::WrongRecord)),
        };
        if should_remove {
            self.remove_record(key)?;
        }
        Ok(())
    }

    fn remove_record(&mut self, key: FileKey) -> Result<(), Error> {
        let Some(entry) = self.records.get(&key) else {
            return Ok(());
        };
        let record_len = entry.file.descriptor.record_len;
        match entry.file.remove() {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(Error::Io(error)),
        }
        self.records.remove(&key);
        self.bytes -= record_len;
        Ok(())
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
    /// once with its verified `record_len`.
    pub(crate) fn write(&mut self, prepared: &PreparedSpill<'_>) -> Result<(), Error> {
        let key = FileKey::from(prepared.reserve());
        if self.lock().records.contains_key(&key) {
            return Err(Error::Io(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "spill record is already registered",
            )));
        }
        let file = SpillFile::write(self, prepared)?;
        let record_len = file.descriptor.record_len;
        let mut registry = self.lock();
        registry.records.insert(
            key,
            Registered {
                file: Arc::new(file),
                reads: 0,
                removing: false,
            },
        );
        registry.bytes += record_len;
        Ok(())
    }

    /// Finds the registered file for `reserve`'s full identity without
    /// taking a read hold.
    pub(crate) fn find(&self, reserve: Reserve) -> Option<Arc<SpillFile>> {
        self.lock()
            .records
            .get(&FileKey::from(reserve))
            .map(|entry| Arc::clone(&entry.file))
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
        let Some(entry) = registry.records.get_mut(&key) else {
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
            key,
            owner: Arc::downgrade(&self.registry),
        })
    }

    /// Reads `job` through one temporary hold; kept as the same single read
    /// path for callers that do not need to run the task separately.
    pub(crate) fn read(&self, job: ReadJob) -> Result<ReadDone, Error> {
        self.take_read(job)?.read()
    }

    /// Signals that the record's last fragment is gone. With no active read
    /// tasks the file is removed now by the step 1 rules; otherwise removal
    /// waits for the actual completion of the last held read task.
    pub(crate) fn remove(&mut self, reserve: Reserve) -> Result<(), Error> {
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

#[derive(Default)]
struct ReadGate {
    started: bool,
    cancelled: bool,
    released: bool,
}

/// A closed, non-cloneable read task holding one file and its original job.
/// It borrows no directory; its actual completion releases the hold once.
pub(crate) struct SpillRead {
    file: Arc<SpillFile>,
    job: ReadJob,
    key: FileKey,
    owner: Weak<Mutex<Registry>>,
    gate: Mutex<ReadGate>,
}

impl SpillRead {
    fn gate(&self) -> MutexGuard<'_, ReadGate> {
        self.gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Runs the held file's I/O and releases the hold when it actually
    /// finishes, including a read refusal or a late response after cancel.
    pub(crate) fn read(&self) -> Result<ReadDone, Error> {
        {
            let mut gate = self.gate();
            if gate.started {
                return Err(Error::Io(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "spill read task already started",
                )));
            }
            if gate.cancelled || gate.released {
                return Err(Error::Io(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "spill read task was cancelled",
                )));
            }
            gate.started = true;
        }
        let result = self.file.read(self.job);
        let release_now = {
            let mut gate = self.gate();
            if gate.released {
                false
            } else {
                gate.released = true;
                true
            }
        };
        let released = if release_now {
            self.release_once()
        } else {
            Ok(())
        };
        match result {
            Err(error) => Err(error),
            Ok(done) => {
                let _ = released;
                Ok(done)
            }
        }
    }

    /// Cancels a task before its I/O starts, releasing its hold without
    /// opening the file. Once I/O has started, its own completion releases.
    pub(crate) fn cancel(&self) -> Result<(), Error> {
        let release_now = {
            let mut gate = self.gate();
            if gate.released {
                return Ok(());
            }
            gate.cancelled = true;
            if gate.started {
                false
            } else {
                gate.released = true;
                true
            }
        };
        if release_now {
            self.release_once()
        } else {
            Ok(())
        }
    }

    fn release_once(&self) -> Result<(), Error> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        let mut registry = owner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        registry.release_read(self.key)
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
        let reserve = prepared.reserve();
        if !dir.accepts(reserve) {
            return Err(Error::WrongReserve);
        }
        let parts = prepared.parts();
        let descriptor = *parts.descriptor();
        if usize::try_from(descriptor.packed_len).ok() != Some(parts.body().len()) {
            return Err(Error::Record(record::Error::Size));
        }
        checked_record_len(&descriptor, parts.geometry().len())?;
        let path = dir.path.join(format!("block-{}", descriptor.id));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(Error::Io)?;
        let written = (|| -> io::Result<()> {
            file.write_all(parts.prefix())?;
            file.write_all(parts.geometry())?;
            file.write_all(parts.body())
        })();
        drop(file);
        if let Err(error) = written {
            let _ = fs::remove_file(&path);
            return Err(Error::Io(error));
        }
        Ok(Self {
            path,
            reserve,
            descriptor,
            geometry_len: parts.geometry().len(),
        })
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
