//! The stash is shared by all worktrees. A position alone can silently
//! select another entry between the list, preview and execution.
mod directories;
mod objects;
mod stack;
mod write;
use super::{validate_paths, Changed, Checkout, Error, Invalid, Stage, TooLarge, Unsupported};
use crate::{cmd, compare, guard, operation, snapshot};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
pub use write::{preview, preview_with_cancel, run, Action, Plan};

fn check(cancelled: &AtomicBool) -> Result<(), Error> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Changed);
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Key {
    pub position: u32,
    pub oid: String,
    /// Digest of the complete shared stack in this observation.
    pub stamp: [u8; 32],
}

pub struct Entry {
    pub key: Key,
    pub message: String,
    pub timestamp: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct File {
    pub path: Vec<u8>,
    pub base: Option<Stage>,
    pub index: Option<Stage>,
    pub working: Option<Stage>,
    pub untracked: bool,
}

fn current(c: &Checkout, version: &str) -> Result<snapshot::Snapshot, Error> {
    let snap = snapshot::read_for_index(c).map_err(|e| match e {
        snapshot::SnapshotError::Changed => Changed,
        snapshot::SnapshotError::Unavailable => Error::Unavailable,
    })?;
    if snap.version != version {
        return Err(Changed);
    }
    Ok(snap)
}

/// Newest first. Never return an incomplete stack as an empty result.
pub fn list(c: &Checkout, version: &str) -> Result<Vec<Entry>, Error> {
    list_with_cancel(c, version, &AtomicBool::new(false))
}

pub fn list_with_cancel(
    c: &Checkout,
    version: &str,
    cancelled: &AtomicBool,
) -> Result<Vec<Entry>, Error> {
    check(cancelled)?;
    current(c, version)?;
    check(cancelled)?;
    let stack = stack::Stack::read(c)?;
    check(cancelled)?;
    c.verify().map_err(|_| Changed)?;
    Ok(stack.entries)
}

fn parents(c: &Checkout, oid: &str, cancelled: &AtomicBool) -> Result<Vec<String>, Error> {
    let raw = cmd::run_git_cancellable(
        c.selected(),
        ["cat-file", "commit", oid]
            .into_iter()
            .map(std::ffi::OsStr::new),
        256 * 1024,
        Some(cancelled),
    )?;
    if raw.truncated {
        return Err(TooLarge);
    }
    raw.bytes
        .split(|b| *b == b'\n')
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.strip_prefix(b"parent "))
        .map(|p| operation::oid(p, oid.len()).ok_or(Unsupported))
        .collect()
}

fn stage(side: Option<compare::Side>) -> Option<Stage> {
    side.map(|s| Stage {
        mode: s.mode,
        oid: s.oid.into(),
    })
}

fn contents(c: &Checkout, oid: &str, cancelled: &AtomicBool) -> Result<Vec<File>, Error> {
    let commits = parents(c, oid, cancelled)?;
    let [base, index, rest @ ..] = commits.as_slice() else {
        return Err(Unsupported);
    };
    if rest.len() > 1 || parents(c, index, cancelled)?.as_slice() != std::slice::from_ref(base) {
        return Err(Unsupported);
    }
    // Read H -> I and I -> W separately. When W equals H, I may still
    // be the only copy of a selected intermediate version.
    let mut files = BTreeMap::new();
    for (from, to, staged) in [
        (base.as_str(), index.as_str(), true),
        (index.as_str(), oid, false),
    ] {
        for change in compare::paths_with_cancel(c.selected(), Some(from), to, cancelled)? {
            let path = change
                .before
                .as_ref()
                .or(change.after.as_ref())
                .ok_or(Invalid)?
                .path
                .clone();
            let before = stage(change.before);
            let after = stage(change.after);
            let file = files.entry(path.clone()).or_insert_with(|| File {
                path,
                base: before.clone(),
                index: before.clone(),
                working: None,
                untracked: false,
            });
            if file.index != before {
                return Err(Changed);
            }
            if staged {
                file.index = after.clone();
            }
            file.working = after;
        }
    }
    let mut files: Vec<_> = files.into_values().collect();
    if let [other] = rest {
        if !parents(c, other, cancelled)?.is_empty() {
            return Err(Unsupported);
        }
        for change in compare::paths_with_cancel(c.selected(), None, other, cancelled)? {
            let entry = change.after.ok_or(Unsupported)?;
            // After rm --cached, U can share a path with H → I → W.
            // Keep both rows, even if the two working images happen to match.
            files.push(File {
                path: entry.path.clone(),
                base: None,
                index: None,
                working: stage(Some(entry)),
                untracked: true,
            });
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
    }
    if files.len() > super::MAX_PATHS
        || files.iter().map(|f| f.path.len()).sum::<usize>() > super::NAME_BYTES
    {
        return Err(TooLarge);
    }
    let mut names: Vec<_> = files.iter().map(|file| file.path.clone()).collect();
    names.dedup();
    validate_paths(&names)?;
    Ok(files)
}

pub fn read(c: &Checkout, version: &str, key: &Key) -> Result<Vec<File>, Error> {
    current(c, version)?;
    stack::Stack::read(c)?.check(key)?;
    let files = contents(c, &key.oid, &AtomicBool::new(false))?;
    stack::Stack::read(c)?.check(key)?;
    c.verify().map_err(|_| Changed)?;
    Ok(files)
}
