//! One prepared history block in its own file inside an isolated directory.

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

/// The directory of one session generation, created under the caller's root.
pub(crate) struct SpillDir {
    path: PathBuf,
    session: u64,
    generation: u64,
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
        })
    }

    fn accepts(&self, reserve: Reserve) -> bool {
        same_pair(self.session, self.generation, reserve)
    }
}

fn same_pair(session: u64, generation: u64, reserve: Reserve) -> bool {
    reserve.session == session && reserve.generation == generation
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
    pub(crate) fn write(dir: &SpillDir, prepared: &PreparedSpill<'_>) -> Result<Self, Error> {
        let reserve = prepared.reserve();
        if !dir.accepts(reserve) {
            return Err(Error::WrongReserve);
        }
        let parts = prepared.parts();
        let descriptor = *parts.descriptor();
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
    pub(crate) fn read(&self, job: ReadJob) -> Result<ReadDone, Error> {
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
        let body_len = usize::try_from(self.descriptor.packed_len)
            .map_err(|_| Error::Record(record::Error::Size))?;
        let total = record::PREFIX_LEN
            .checked_add(self.geometry_len)
            .and_then(|len| len.checked_add(body_len))
            .ok_or(Error::Record(record::Error::Size))?;
        if u64::try_from(total).ok() != Some(self.descriptor.record_len) {
            return Err(Error::Record(record::Error::Size));
        }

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
    pub(crate) fn remove(&self) -> io::Result<()> {
        fs::remove_file(&self.path)
    }
}

#[cfg(test)]
mod tests;
