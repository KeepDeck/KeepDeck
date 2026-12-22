//! The write attempt for one prepared spill record: count the bytes actually
//! written, close the file, and settle a failed attempt without losing the
//! leftover record when cleanup itself fails.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use keepdeck_vt::record::{self, PreparedSpill};

#[cfg(feature = "bench-window")]
use super::cost;
use super::{checked_record_len, Error, SpillDir, SpillFile};

/// One write attempt's outcome. A failure before `create_new` never removes or
/// registers anything; a failure after creation either cleans the file or
/// carries the leftover path and its actual byte count for the owner.
pub(super) enum Attempt {
    Written(SpillFile),
    Refused(Error),
    Cleaned(io::Error),
    Leftover {
        write: io::Error,
        cleanup: io::Error,
        path: PathBuf,
        bytes: u64,
    },
}

/// A write failure returned through the owning directory.
#[derive(Debug)]
pub(crate) enum WriteError {
    /// The instance quota lacks `missing` bytes to fit the record, which
    /// takes `needed`; no file was opened.
    Quota { needed: u64, missing: u64 },
    /// The free space, less what is kept of it, is `missing` bytes short of
    /// the record; no file was opened.
    NoSpace { missing: u64 },
    /// The free-space query itself failed before a file was opened.
    FreeSpace(io::Error),
    /// Refused before a file was created or registered.
    Refused(Error),
    /// A created file's write failed and its cleanup removed it (or it was
    /// already gone), leaving the registry and accounting unchanged.
    Cleaned(io::Error),
    /// Both the write and the cleanup failed; the leftover file remains
    /// registered only for a later removal with its actual `bytes`.
    Leftover {
        write: io::Error,
        cleanup: io::Error,
        bytes: u64,
    },
    /// The owning directory has started or completed closing.
    Closed,
}

struct CountedWriter<'a, W> {
    file: &'a mut W,
    written: u64,
}

impl<'a, W: Write> CountedWriter<'a, W> {
    fn new(file: &'a mut W) -> Self {
        Self { file, written: 0 }
    }

    fn written(&self) -> u64 {
        self.written
    }
}

impl<W: Write> Write for CountedWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.file.write(buf)?;
        self.written += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// A prepared record whose sections are as long as its descriptor says, which
/// [`measure`] alone tells: nothing else is written.
pub(super) struct Measured<'a> {
    prepared: &'a PreparedSpill<'a>,
    record_len: u64,
}

impl Measured<'_> {
    /// The exact length of the record, to be reserved for it.
    pub(super) fn record_len(&self) -> u64 {
        self.record_len
    }

    /// The record's file, once it is written at `path`, which it has to
    /// itself.
    pub(super) fn file_at(&self, path: PathBuf) -> SpillFile {
        let parts = self.prepared.parts();
        SpillFile {
            path,
            reserve: self.prepared.reserve(),
            descriptor: *parts.descriptor(),
            geometry_len: parts.geometry().len(),
            #[cfg(feature = "bench-window")]
            at: None,
        }
    }
}

/// Verifies the prepared sections, once for a write, before any file or quota
/// change.
pub(super) fn measure<'a>(prepared: &'a PreparedSpill<'_>) -> Result<Measured<'a>, Error> {
    let parts = prepared.parts();
    let descriptor = parts.descriptor();
    if usize::try_from(descriptor.packed_len).ok() != Some(parts.body().len()) {
        return Err(Error::Record(record::Error::Size));
    }
    let record_len = checked_record_len(descriptor, parts.geometry().len())?;
    Ok(Measured {
        prepared,
        record_len,
    })
}

/// A new file at `path` to write, its owner's alone.
pub(super) fn create_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Writes `record`'s sections one after another, up to the first failure, and
/// tells how many of its bytes `file` took.
pub(super) fn write_sections<W: Write>(
    file: &mut W,
    record: &Measured<'_>,
) -> (io::Result<()>, u64) {
    let parts = record.prepared.parts();
    let mut writer = CountedWriter::new(file);
    let written = writer
        .write_all(parts.prefix())
        .and_then(|()| writer.write_all(parts.geometry()))
        .and_then(|()| writer.write_all(parts.body()));
    let bytes = writer.written();
    (written, bytes)
}

/// Writes `record` to a new file of its own in `dir`, which has accepted its
/// Reserve.
pub(super) fn attempt(dir: &SpillDir, record: &Measured<'_>) -> Attempt {
    attempt_through(dir, record, |file| file)
}

/// The attempt with its new file written through what `through` makes of it,
/// which owns the file: dropping it closes the file.
pub(super) fn attempt_through<W: Write>(
    dir: &SpillDir,
    record: &Measured<'_>,
    through: impl FnOnce(File) -> W,
) -> Attempt {
    let id = record.prepared.parts().descriptor().id;
    let path = dir.path.join(super::block_file_name(id));
    #[cfg(feature = "bench-window")]
    let creating = cost::begin(cost::FileOp::Create);
    let file = match create_file(&path) {
        Ok(file) => file,
        Err(error) => return Attempt::Refused(Error::Io(error)),
    };
    #[cfg(feature = "bench-window")]
    drop(creating);
    let mut file = through(file);
    let (written, bytes) = {
        #[cfg(feature = "bench-window")]
        let _writing = cost::begin(cost::FileOp::Data);
        write_sections(&mut file, record)
    };
    #[cfg(feature = "bench-window")]
    let closing = cost::begin(cost::FileOp::Close);
    drop(file);
    #[cfg(feature = "bench-window")]
    drop(closing);
    if let Err(write) = written {
        return match fs::remove_file(&path) {
            Ok(()) => Attempt::Cleaned(write),
            Err(cleanup) if cleanup.kind() == io::ErrorKind::NotFound => Attempt::Cleaned(write),
            Err(cleanup) => Attempt::Leftover {
                write,
                cleanup,
                path,
                bytes,
            },
        };
    }
    Attempt::Written(record.file_at(path))
}
