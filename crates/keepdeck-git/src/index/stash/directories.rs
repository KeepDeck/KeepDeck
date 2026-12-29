//! Only an approved stash restore may recreate a missing directory.
//! Git removes empty parents when it stashes the last untracked file.
use super::{Changed, Error, Invalid, TooLarge, Unsupported};
use crate::index::discard;
use keepdeck_fs::beneath::open_beneath;
use rustix::fs::{mkdirat, Mode};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

type Id = (u64, u64);

// Some pins the existing parent. None means this batch creates it first.
#[derive(Default, Hash)]
pub(super) struct Missing(BTreeMap<PathBuf, Option<Id>>);

fn parent(path: &[u8]) -> Result<&Path, Error> {
    Path::new(OsStr::from_bytes(path)).parent().ok_or(Invalid)
}

impl Missing {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn record(&mut self, root: &File, path: &[u8]) -> Result<Id, Error> {
        let mut dir = root.try_clone()?;
        let mut prefix = PathBuf::new();
        let mut missing = false;
        for part in parent(path)? {
            prefix.push(part);
            let mut existing = None;
            if !missing {
                match open_beneath(&dir, Path::new(part)) {
                    Ok(child) if child.metadata()?.is_dir() => {
                        dir = child;
                        continue;
                    }
                    Err(e) if e.kind() == ErrorKind::NotFound => {
                        existing = Some(discard::id(&dir)?);
                        missing = true;
                    }
                    _ => return Err(Unsupported),
                }
            }
            if self
                .0
                .insert(prefix.clone(), existing)
                .is_some_and(|old| old != existing)
            {
                return Err(Changed);
            }
            if self.0.len() > discard::MAX_FILES {
                return Err(TooLarge);
            }
        }
        if !missing {
            return Err(Changed);
        }
        discard::id(&dir)
    }

    pub(super) fn create(&self, root: &File, work: &mut [discard::Entry]) -> Result<(), Error> {
        let mut created = BTreeMap::new();
        for (path, expected) in &self.0 {
            let at = path.parent().ok_or(Invalid)?;
            let dir = if at.as_os_str().is_empty() {
                root.try_clone()?
            } else {
                open_beneath(root, at).map_err(|_| Changed)?
            };
            if Some(&discard::id(&dir)?) != expected.as_ref().or_else(|| created.get(at)) {
                return Err(Changed);
            }
            let name = path.file_name().ok_or(Invalid)?;
            mkdirat(&dir, name, Mode::from_raw_mode(0o700)).map_err(|_| Changed)?;
            let child = open_beneath(&dir, Path::new(name)).map_err(|_| Changed)?;
            if !child.metadata()?.is_dir() {
                return Err(Changed);
            }
            dir.sync_all()?;
            created.insert(path.clone(), discard::id(&child)?);
        }
        for entry in work {
            if let Some(id) = created.get(parent(&entry.path)?) {
                entry.parent = *id;
            }
        }
        Ok(())
    }
}
