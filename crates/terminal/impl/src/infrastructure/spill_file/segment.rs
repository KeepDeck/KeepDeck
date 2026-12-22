//! Many records in one file, appended one after another in the form each has
//! in a file of its own. An experiment: nothing in the app writes one yet.
//!
//! Every byte up to the last whole record's end belongs to a record whose
//! address was given out. A record cut short gives none, and the file is cut
//! back to that end.

use std::fs::File;
use std::io::{self, Seek, SeekFrom};
use std::path::Path;

use super::read::Address;
use super::write::{create_file, write_sections, Measured};

/// The most bytes a segment takes unless told otherwise.
const CAPACITY: u64 = 1 << 20;

/// One segment's file, open to append to.
pub(super) struct Segment {
    file: File,
    capacity: u64,
    /// Where the last whole record ends, which is where the next one goes.
    end: u64,
    /// Whether the file could not be cut back to `end`: nothing is appended
    /// any more.
    closed: bool,
}

/// Why a record was not appended. Those before it are where they were.
#[derive(Debug)]
pub(super) enum AppendError {
    /// Only `room` bytes are left, fewer than it takes: nothing was written.
    Full { room: u64 },
    /// Its write failed, and the file was cut back: the next one may follow.
    Cut(io::Error),
    /// Its write failed and so did cutting the file back, which leaves
    /// `bytes` of it past the last whole record: the segment is closed.
    Torn {
        write: io::Error,
        cleanup: io::Error,
        bytes: u64,
    },
    /// The segment was closed by an earlier failure: nothing was written.
    Closed,
}

impl Segment {
    /// An empty segment in a new file at `path`.
    pub(super) fn create(path: &Path) -> io::Result<Self> {
        Self::with_capacity(path, CAPACITY)
    }

    /// The same, taking `capacity` bytes at most.
    pub(super) fn with_capacity(path: &Path, capacity: u64) -> io::Result<Self> {
        Ok(Self {
            file: create_file(path)?,
            capacity,
            end: 0,
            closed: false,
        })
    }

    /// Appends `record` whole, and tells where it lies.
    pub(super) fn append(&mut self, record: &Measured<'_>) -> Result<Address, AppendError> {
        self.append_by(record, write_sections)
    }

    /// The same, the record written at the file's position by `write`, which
    /// tells how many bytes reached the file.
    pub(super) fn append_by(
        &mut self,
        record: &Measured<'_>,
        write: impl FnOnce(&mut File, &Measured<'_>) -> (io::Result<()>, u64),
    ) -> Result<Address, AppendError> {
        if self.closed {
            return Err(AppendError::Closed);
        }
        let (len, room) = (record.record_len(), self.capacity - self.end);
        if len > room {
            return Err(AppendError::Full { room });
        }
        let (written, bytes) = write(&mut self.file, record);
        if let Err(write) = written {
            return Err(self.cut_back(write, bytes));
        }
        let offset = self.end;
        self.end += len;
        Ok(Address { offset, len })
    }

    /// Takes the `bytes` of a record that failed with `write` off the file's
    /// end, for the next one to go in their place.
    fn cut_back(&mut self, write: io::Error, bytes: u64) -> AppendError {
        let cut = self.file.set_len(self.end);
        let bytes = if cut.is_ok() { 0 } else { bytes };
        match cut.and_then(|()| self.file.seek(SeekFrom::Start(self.end))) {
            Ok(_) => AppendError::Cut(write),
            Err(cleanup) => {
                self.closed = true;
                AppendError::Torn {
                    write,
                    cleanup,
                    bytes,
                }
            }
        }
    }
}
