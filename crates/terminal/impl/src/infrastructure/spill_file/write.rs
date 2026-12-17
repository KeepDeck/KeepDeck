//! The write attempt for one prepared spill record: count the bytes actually
//! written, close the file, and settle a failed attempt without losing the
//! leftover record when cleanup itself fails.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use keepdeck_vt::record::{self, PreparedSpill};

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

struct CountedWriter<'a> {
    file: &'a mut File,
    written: u64,
}

impl<'a> CountedWriter<'a> {
    fn new(file: &'a mut File) -> Self {
        Self { file, written: 0 }
    }

    fn written(&self) -> u64 {
        self.written
    }
}

impl Write for CountedWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.file.write(buf)?;
        self.written += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

pub(super) fn attempt(dir: &SpillDir, prepared: &PreparedSpill<'_>) -> Attempt {
    let reserve = prepared.reserve();
    if !dir.accepts(reserve) {
        return Attempt::Refused(Error::WrongReserve);
    }
    let parts = prepared.parts();
    let descriptor = *parts.descriptor();
    if usize::try_from(descriptor.packed_len).ok() != Some(parts.body().len()) {
        return Attempt::Refused(Error::Record(record::Error::Size));
    }
    if let Err(error) = checked_record_len(&descriptor, parts.geometry().len()) {
        return Attempt::Refused(error);
    }
    let geometry_len = parts.geometry().len();
    let path = dir.path.join(super::block_file_name(descriptor.id));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = match options.open(&path) {
        Ok(file) => file,
        Err(error) => return Attempt::Refused(Error::Io(error)),
    };
    let (written, bytes) = {
        let mut writer = CountedWriter::new(&mut file);
        let written = writer
            .write_all(parts.prefix())
            .and_then(|()| writer.write_all(parts.geometry()))
            .and_then(|()| writer.write_all(parts.body()));
        let bytes = writer.written();
        (written, bytes)
    };
    drop(file);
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
