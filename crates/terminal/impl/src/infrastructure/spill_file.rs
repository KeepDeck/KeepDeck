//! One prepared history block in its own file inside an isolated directory.
//! The directory keeps the registered records and their accounting; an
//! individual file performs only its own file I/O.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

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

/// The directory of one session generation, created under the caller's root.
///
/// It is the one owner of its registered files: a successful write registers
/// the record once with its verified `record_len`, a read finds it by the
/// actual reserve of its job, and an explicit removal unregisters it only
/// after its file is gone or already missing.
pub(crate) struct SpillDir {
    path: PathBuf,
    session: u64,
    generation: u64,
    registered: BTreeMap<FileKey, SpillFile>,
    bytes: u64,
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
            registered: BTreeMap::new(),
            bytes: 0,
        })
    }

    fn accepts(&self, reserve: Reserve) -> bool {
        same_pair(self.session, self.generation, reserve)
    }

    /// Writes `prepared`'s record through this owner and registers it exactly
    /// once with its verified `record_len`.
    pub(crate) fn write(&mut self, prepared: &PreparedSpill<'_>) -> Result<(), Error> {
        let key = FileKey::from(prepared.reserve());
        if self.registered.contains_key(&key) {
            return Err(Error::Io(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "spill record is already registered",
            )));
        }
        let file = SpillFile::write(self, prepared)?;
        let record_len = file.descriptor.record_len;
        self.registered.insert(key, file);
        self.bytes += record_len;
        Ok(())
    }

    /// Finds the registered file for `reserve`'s full identity.
    pub(crate) fn find(&self, reserve: Reserve) -> Option<&SpillFile> {
        self.registered.get(&FileKey::from(reserve))
    }

    /// Reads the registered file for `job`'s actual reserve after all identity
    /// checks have refused a foreign job before opening the file.
    pub(crate) fn read(&self, job: ReadJob) -> Result<ReadDone, Error> {
        let reserve = job.reserve();
        if !self.accepts(reserve) {
            return Err(Error::WrongReserve);
        }
        let Some(file) = self.find(reserve) else {
            return Err(Error::Record(record::Error::WrongRecord));
        };
        file.read(job)
    }

    /// Explicitly removes the registered file for `reserve`, unregistering it
    /// and releasing its bytes once after removal or `NotFound`.
    pub(crate) fn remove(&mut self, reserve: Reserve) -> Result<(), Error> {
        if !self.accepts(reserve) {
            return Err(Error::WrongReserve);
        }
        let key = FileKey::from(reserve);
        let Some(file) = self.registered.get(&key) else {
            return Err(Error::Record(record::Error::WrongRecord));
        };
        let record_len = file.descriptor.record_len;
        match file.remove() {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(Error::Io(error)),
        }
        self.registered.remove(&key);
        self.bytes -= record_len;
        Ok(())
    }

    /// How many records are registered in this directory.
    pub(crate) fn files(&self) -> usize {
        self.registered.len()
    }

    /// How many record bytes the registered files occupy.
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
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
        if !same_pair(self.reserve.session, self.reserve.generation, job.reserve()) {
            return Err(Error::WrongReserve);
        }
        if job.reserve() != self.reserve || job.descriptor() != self.descriptor {
            return Err(Error::Record(record::Error::WrongRecord));
        }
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
