use super::{failure, Changed, SnapshotError, Unavailable};
use crate::blob::{Body, BLOB_MAX_BYTES};
use crate::checkout::Checkout;
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, stat_of, Kind, Stat};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// One worktree side, bound to the exact observation hashed into the version.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorktreeFile {
    /// Row in the original, unfiltered status.
    pub index: usize,
    pub(super) path: Box<[u8]>,
    pub(super) mode: Option<u32>,
    pub(crate) stat: Stat,
}

impl WorktreeFile {
    /// Size and kind of the observed data, including the link itself.
    pub fn stat(&self) -> Stat {
        self.stat
    }

    /// The caller checks checkout identity around the whole comparison.
    pub fn read(&self, checkout: &Checkout, cancelled: &AtomicBool) -> Result<Body, SnapshotError> {
        let dir = open_dir(checkout.selected()).map_err(failure)?;
        let path = Path::new(OsStr::from_bytes(&self.path));
        self.verify(stat_beneath(&dir, path))?;
        match (self.stat.kind, self.mode) {
            (Kind::Dir, Some(0o160000)) => Ok(Body::Gitlink),
            // With core.symlinks=false Git stores the target in a regular
            // file but keeps the link mode in the worktree status.
            (Kind::Link, None | Some(0o120000)) | (Kind::File, Some(0o120000)) => {
                Ok(Body::Symlink)
            }
            (Kind::File, None | Some(0o100644 | 0o100755)) => {
                let size = self.stat.len;
                if size > BLOB_MAX_BYTES as u64 {
                    let file = open_beneath(&dir, path).map_err(failure)?;
                    self.verify(stat_of(&file))?;
                    self.verify(stat_beneath(&dir, path))?;
                    return Ok(Body::TooLarge { size });
                }
                let mut bytes = Vec::with_capacity(size as usize);
                self.chunks(&dir, path, cancelled, |part| bytes.extend_from_slice(part))?;
                Ok(Body::Bytes(bytes))
            }
            (Kind::Other, _) | (Kind::Dir, _) => Err(Unavailable),
            _ => Err(Changed),
        }
    }

    /// Consume the observed bytes without the viewer's allocation or cap.
    /// The caller budgets stat().len before starting and discards all
    /// output on failure. Links contribute their spelling, never a target.
    pub fn stream(
        &self,
        checkout: &Checkout,
        cancelled: &AtomicBool,
        mut emit: impl FnMut(&[u8]),
    ) -> Result<(), SnapshotError> {
        let dir = open_dir(checkout.selected()).map_err(failure)?;
        let path = Path::new(OsStr::from_bytes(&self.path));
        self.verify(stat_beneath(&dir, path))?;
        match self.stat.kind {
            Kind::File => self.chunks(&dir, path, cancelled, emit),
            Kind::Link => {
                let parent = path.parent().ok_or(Changed)?;
                let nested;
                let at = if parent.as_os_str().is_empty() {
                    &dir
                } else {
                    nested = open_beneath(&dir, parent).map_err(failure)?;
                    &nested
                };
                let leaf = path.file_name().ok_or(Changed)?;
                let link = rustix::fs::readlinkat(at, leaf, Vec::new()).map_err(|_| Changed)?;
                if link.as_bytes().len() as u64 != self.stat.len {
                    return Err(Changed);
                }
                self.verify(stat_beneath(&dir, path))?;
                emit(link.as_bytes());
                Ok(())
            }
            _ => Err(Unavailable),
        }
    }

    fn chunks(
        &self,
        dir: &File,
        path: &Path,
        cancelled: &AtomicBool,
        mut emit: impl FnMut(&[u8]),
    ) -> Result<(), SnapshotError> {
        let file = open_beneath(dir, path).map_err(failure)?;
        self.verify(stat_of(&file))?;
        let mut reader = (&file).take(self.stat.len + 1);
        let mut chunk = [0; 16 * 1024];
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Err(Unavailable);
            }
            let count = reader.read(&mut chunk).map_err(failure)?;
            if count == 0 {
                if reader.limit() != 1 {
                    return Err(Changed);
                }
                break;
            }
            if reader.limit() == 0 {
                return Err(Changed);
            }
            emit(&chunk[..count]);
        }
        self.verify(stat_of(&file))?;
        self.verify(stat_beneath(dir, path))
    }

    fn verify(&self, current: io::Result<Stat>) -> Result<(), SnapshotError> {
        if current.map_err(failure)? != self.stat {
            return Err(Changed);
        }
        Ok(())
    }
}
