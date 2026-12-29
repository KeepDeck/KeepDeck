use super::{failure, Changed, SnapshotError, Unavailable};
use crate::blob::{Body, BLOB_MAX_BYTES};
use crate::checkout::Checkout;
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, stat_of, Kind, Stat};
use std::ffi::OsStr;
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
    /// The caller checks checkout identity around the whole comparison.
    pub fn read(&self, checkout: &Checkout, cancelled: &AtomicBool) -> Result<Body, SnapshotError> {
        let dir = open_dir(checkout.selected()).map_err(failure)?;
        let path = Path::new(OsStr::from_bytes(&self.path));
        self.verify(stat_beneath(&dir, path))?;
        let file = match (self.stat.kind, self.mode) {
            (Kind::Dir, Some(0o160000)) => return Ok(Body::Gitlink),
            // With core.symlinks=false Git stores the target in a regular
            // file but keeps the link mode in the worktree status.
            (Kind::Link, None | Some(0o120000)) | (Kind::File, Some(0o120000)) => {
                return Ok(Body::Symlink)
            }
            (Kind::File, None | Some(0o100644 | 0o100755)) => {
                open_beneath(&dir, path).map_err(failure)?
            }
            (Kind::Other, _) | (Kind::Dir, _) => return Err(Unavailable),
            _ => return Err(Changed),
        };
        self.verify(stat_of(&file))?;
        let size = self.stat.len;
        let body = if size > BLOB_MAX_BYTES as u64 {
            Body::TooLarge { size }
        } else {
            let mut reader = (&file).take(size + 1);
            let mut bytes = Vec::with_capacity(size as usize);
            let mut chunk = [0; 16 * 1024];
            loop {
                if cancelled.load(Ordering::Acquire) {
                    return Err(Unavailable);
                }
                let count = reader.read(&mut chunk).map_err(failure)?;
                if count == 0 {
                    break;
                }
                bytes.extend_from_slice(&chunk[..count]);
            }
            if bytes.len() as u64 != size {
                return Err(Changed);
            }
            Body::Bytes(bytes)
        };
        self.verify(stat_of(&file))?;
        self.verify(stat_beneath(&dir, path))?;
        Ok(body)
    }

    fn verify(&self, current: io::Result<Stat>) -> Result<(), SnapshotError> {
        if current.map_err(failure)? != self.stat {
            return Err(Changed);
        }
        Ok(())
    }
}
