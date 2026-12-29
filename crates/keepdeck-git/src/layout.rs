//! Paths reported by Git for one checkout. Discovery grants no access to the
//! rest of a repository when the caller supplied a directory below its root.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::cmd::probe_paths;
use crate::GitError;

const ROOT: &str = "--show-toplevel";
pub(crate) const PRIVATE: &str = "--absolute-git-dir";
pub(crate) const COMMON: &str = "--git-common-dir";

/// Absolute, canonical directories. HEAD and the index live under `private`.
/// The object database and shared refs belong to `common`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Layout {
    pub root: PathBuf,
    pub private: PathBuf,
    pub common: PathBuf,
}

fn invalid() -> GitError {
    GitError::InvalidInput("invalid Git directory response".into())
}

pub(crate) fn path_from_bytes(bytes: &[u8]) -> Result<&Path, GitError> {
    #[cfg(unix)]
    let path = {
        use std::os::unix::ffi::OsStrExt;
        Path::new(std::ffi::OsStr::from_bytes(bytes))
    };
    #[cfg(not(unix))]
    let path = Path::new(std::str::from_utf8(bytes).map_err(|_| invalid())?);

    Ok(path)
}

fn directory(bytes: &[u8]) -> Result<PathBuf, GitError> {
    let path = path_from_bytes(bytes)?;
    if !path.is_absolute() {
        return Err(invalid());
    }
    let canonical = path.canonicalize().map_err(|_| invalid())?;
    if !canonical.is_dir() {
        return Err(invalid());
    }
    Ok(canonical)
}

pub(crate) fn path(dir: &Path, flag: &str) -> Result<PathBuf, GitError> {
    probe_path(dir, flag, None)
}

fn probe_path(dir: &Path, flag: &str, cancelled: Option<&AtomicBool>) -> Result<PathBuf, GitError> {
    let output = probe_paths(dir, &[flag], cancelled)?;
    directory(output.strip_suffix(b"\n").ok_or_else(invalid)?)
}

pub(crate) fn root(dir: &Path) -> Result<PathBuf, GitError> {
    path(dir, ROOT)
}

/// Discover a checkout without asking for a commit. An empty repository has
/// a layout too. Bare repos and the inside of a gitdir have no working tree.
pub fn discover(dir: &Path) -> Result<Layout, GitError> {
    discover_with_cancel(dir, None)
}

pub(crate) fn discover_with_cancel(
    dir: &Path,
    cancelled: Option<&AtomicBool>,
) -> Result<Layout, GitError> {
    let output = probe_paths(
        dir,
        &[
            "--is-inside-work-tree",
            "--is-inside-git-dir",
            ROOT,
            PRIVATE,
            COMMON,
        ],
        cancelled,
    )?;
    // A linked checkout can be nested in a bare common directory. Only Git
    // knows which side of that boundary the supplied folder belongs to.
    let output = output.strip_prefix(b"true\nfalse\n").ok_or_else(invalid)?;
    let paths = output.strip_suffix(b"\n").ok_or_else(invalid)?;
    let mut lines = paths.split(|byte| *byte == b'\n');
    let layout = match (lines.next(), lines.next(), lines.next(), lines.next()) {
        (Some(top), Some(private), Some(common), None) => Layout {
            root: directory(top)?,
            private: directory(private)?,
            common: directory(common)?,
        },
        // rev-parse has no NUL delimiter for these flags. Ask separately
        // when a directory itself contains a newline.
        (_, _, _, Some(_)) => Layout {
            root: probe_path(dir, ROOT, cancelled)?,
            private: probe_path(dir, PRIVATE, cancelled)?,
            common: probe_path(dir, COMMON, cancelled)?,
        },
        _ => return Err(invalid()),
    };
    let folder = dir.canonicalize().map_err(|_| invalid())?;
    if !folder.starts_with(&layout.root) {
        return Err(invalid());
    }
    Ok(layout)
}
