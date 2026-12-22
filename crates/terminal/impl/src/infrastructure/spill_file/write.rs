//! The write attempt for one prepared spill record: count the bytes actually
//! written, close the file, and settle a failed attempt without losing the
//! leftover record when cleanup itself fails.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use keepdeck_vt::record::{self, Descriptor, PreparedSpill};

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
    /// The instance quota lacks `missing` bytes to fit the record; no file
    /// was opened.
    Quota { missing: u64 },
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

/// Verifies the prepared sections before any file or quota change and returns
/// the descriptor, geometry length, and exact record length to reserve.
pub(super) fn measure(prepared: &PreparedSpill<'_>) -> Result<(Descriptor, usize, u64), Error> {
    let parts = prepared.parts();
    let descriptor = *parts.descriptor();
    if usize::try_from(descriptor.packed_len).ok() != Some(parts.body().len()) {
        return Err(Error::Record(record::Error::Size));
    }
    let geometry_len = parts.geometry().len();
    let record_len = checked_record_len(&descriptor, geometry_len)?;
    Ok((descriptor, geometry_len, record_len))
}

pub(super) fn attempt(dir: &SpillDir, prepared: &PreparedSpill<'_>) -> Attempt {
    attempt_through(dir, prepared, |file| file)
}

/// The attempt with its new file written through what `through` makes of it,
/// which owns the file: dropping it closes the file.
pub(super) fn attempt_through<W: Write>(
    dir: &SpillDir,
    prepared: &PreparedSpill<'_>,
    through: impl FnOnce(File) -> W,
) -> Attempt {
    let reserve = prepared.reserve();
    if !dir.accepts(reserve) {
        return Attempt::Refused(Error::WrongReserve);
    }
    let parts = prepared.parts();
    let (descriptor, geometry_len, _) = match measure(prepared) {
        Ok(measured) => measured,
        Err(error) => return Attempt::Refused(error),
    };
    let path = dir.path.join(super::block_file_name(descriptor.id));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(feature = "bench-window")]
    let creating = cost::begin(cost::FileOp::Create);
    let file = match options.open(&path) {
        Ok(file) => file,
        Err(error) => return Attempt::Refused(Error::Io(error)),
    };
    #[cfg(feature = "bench-window")]
    drop(creating);
    let mut file = through(file);
    let (written, bytes) = {
        #[cfg(feature = "bench-window")]
        let _writing = cost::begin(cost::FileOp::Data);
        let mut writer = CountedWriter::new(&mut file);
        let written = writer
            .write_all(parts.prefix())
            .and_then(|()| writer.write_all(parts.geometry()))
            .and_then(|()| writer.write_all(parts.body()));
        let bytes = writer.written();
        (written, bytes)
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
    Attempt::Written(SpillFile {
        path,
        reserve,
        descriptor,
        geometry_len,
    })
}
