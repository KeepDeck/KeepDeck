//! Keep the identity of a selected directory and its Git checkout across
//! asynchronous reads. An open directory keeps its inode from being reused.

mod facts;
pub mod setup;

pub use facts::{open_if_present, read_facts, Facts, FactsError, Kind};

use crate::layout::{discover, discover_with_cancel, Layout};
use crate::GitError;
use std::fs::{self, File};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Debug)]
struct Directory {
    path: PathBuf,
    file: File,
}

impl Directory {
    fn open(path: &Path) -> Result<Self, GitError> {
        let path = path.canonicalize().map_err(|_| changed())?;
        if !path.is_dir() {
            return Err(changed());
        }
        let file = File::open(&path).map_err(|_| changed())?;
        Ok(Self { path, file })
    }

    fn current(&self) -> bool {
        let Ok(held) = self.file.metadata() else {
            return false;
        };
        let Ok(at_path) = fs::symlink_metadata(&self.path) else {
            return false;
        };
        at_path.is_dir() && at_path.dev() == held.dev() && at_path.ino() == held.ino()
    }

    fn selected_at(&self, requested: &Path) -> bool {
        self.current() && requested.canonicalize().is_ok_and(|path| path == self.path)
    }
}

fn changed() -> GitError {
    GitError::InvalidInput("checkout changed or unavailable".into())
}

/// A checkout and the original selection, which can be a symlink or a
/// subdirectory. Holds two to four descriptors until the last reader drops it.
#[derive(Debug)]
pub struct Checkout {
    requested: PathBuf,
    selected: Directory,
    layout: Layout,
    other_dirs: Vec<Directory>,
}

impl Checkout {
    pub fn open(requested: &Path) -> Result<Self, GitError> {
        if !requested.is_absolute() {
            return Err(changed());
        }
        let result = Self::capture(requested)?;
        result.verify()?;
        Ok(result)
    }

    /// Bracket one read with discovery and verification. Keep the unverified
    /// checkout private and discard the result if Git's routing changed.
    pub(crate) fn read_once<T>(
        requested: &Path,
        read: impl FnOnce(&Path, &Layout) -> Result<T, GitError>,
    ) -> Result<T, GitError> {
        let held = Self::capture(requested)?;
        let result = read(held.selected(), held.layout())?;
        held.verify()?;
        Ok(result)
    }

    fn capture(requested: &Path) -> Result<Self, GitError> {
        let selected = Directory::open(requested)?;
        let layout = discover(&selected.path)?;
        Self::with_layout(requested, selected, layout)
    }

    fn with_layout(
        requested: &Path,
        selected: Directory,
        layout: Layout,
    ) -> Result<Self, GitError> {
        let mut other_dirs = Vec::new();
        for path in [&layout.root, &layout.private, &layout.common] {
            if path != &selected.path && !other_dirs.iter().any(|d: &Directory| d.path == *path) {
                let dir = Directory::open(path)?;
                if dir.path != *path {
                    return Err(changed());
                }
                other_dirs.push(dir);
            }
        }
        Ok(Self {
            requested: requested.to_owned(),
            selected,
            layout,
            other_dirs,
        })
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The canonical directory to pass to Git. Never widen to the checkout
    /// root for a file request scoped to a subdirectory.
    pub fn selected(&self) -> &Path {
        &self.selected.path
    }

    fn current(&self) -> bool {
        self.selected.selected_at(&self.requested) && self.other_dirs.iter().all(Directory::current)
    }

    /// Check both directory identity and Git's routing through .git and
    /// commondir. Use around a read and discard its result on either failure.
    /// This is not a lock against concurrent filesystem changes.
    pub fn verify(&self) -> Result<(), GitError> {
        self.verify_with_cancel(None)
    }

    /// Interrupt Git's path probes when the owner abandons a read.
    pub fn verify_with_cancel(&self, cancelled: Option<&AtomicBool>) -> Result<(), GitError> {
        if !self.current()
            || discover_with_cancel(self.selected(), cancelled)? != self.layout
            || !self.current()
        {
            return Err(changed());
        }
        Ok(())
    }
}
