//! Worktree-local evidence of an operation. Neither conflicts in the index
//! nor their absence identify an operation or say whether it can continue.

pub mod branch;
pub mod control;
pub mod plan;
pub mod remote;
pub mod rewrite;
pub mod single;
pub mod start;
pub mod tag;
pub mod worktree;

use crate::checkout::Checkout;
use crate::guard;
use crate::head::is_commit_sha;
use crate::GitError;
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, Kind};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::str;
use std::sync::atomic::AtomicBool;

// Process-local change detector for plans. Configuration values never
// need to leave this adapter to compare two observations.
pub(crate) fn fingerprint(value: impl std::hash::Hash) -> u64 {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    use std::sync::OnceLock;
    static SEED: OnceLock<RandomState> = OnceLock::new();
    SEED.get_or_init(RandomState::new).hash_one(value)
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub enum RebaseBackend {
    Merge,
    Apply,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub struct Progress {
    pub step: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub enum Operation {
    None,
    Merge {
        heads: Vec<String>,
    },
    Rebase {
        backend: RebaseBackend,
        progress: Progress,
        head: Option<String>,
        /// Original destination, even after earlier steps moved HEAD.
        onto: Option<String>,
    },
    Am {
        progress: Progress,
    },
    CherryPick {
        head: Option<String>,
        sequenced: bool,
    },
    Revert {
        head: Option<String>,
        sequenced: bool,
    },
    /// A marker exists but required data is absent or malformed.
    Incomplete,
    /// More than one operation is indicated, including nested operations.
    Ambiguous,
}

fn unavailable() -> GitError {
    GitError::InvalidInput("Git operation unavailable".into())
}

/// Read only the selected worktree's markers. Discard the result if Git's
/// routing or the directory identity changed during the read.
pub fn read(checkout: &Checkout) -> Result<Operation, GitError> {
    checkout.verify().map_err(|_| unavailable())?;
    let operation = read_inside_verification(checkout)?;
    checkout.verify().map_err(|_| unavailable())?;
    Ok(operation)
}

/// The enclosing read verifies the checkout before and after its observations.
pub(crate) fn read_inside_verification(checkout: &Checkout) -> Result<Operation, GitError> {
    let dir = open_dir(&checkout.layout().private).map_err(|_| unavailable())?;
    inspect(&dir, checkout.selected())
}

fn exists(dir: &File, name: &str, expected: Kind) -> Result<bool, GitError> {
    match stat_beneath(dir, Path::new(name)) {
        Ok(stat) if stat.kind == expected => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        _ => Err(unavailable()),
    }
}

fn marker(dir: &File, name: &str, limit: u64) -> Result<Option<Vec<u8>>, GitError> {
    if !exists(dir, name, Kind::File)? {
        return Ok(None);
    }
    let file = open_beneath(dir, Path::new(name)).map_err(|_| unavailable())?;
    let meta = file.metadata().map_err(|_| unavailable())?;
    if !meta.is_file() || meta.len() > limit {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unavailable())?;
    if bytes.len() as u64 != meta.len() {
        return Err(unavailable());
    }
    Ok(Some(bytes))
}

pub(crate) fn git(path: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
    git_with_cancel(path, args, None)
}

fn git_with_cancel(
    path: &Path,
    args: &[&str],
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<u8>, GitError> {
    let output = guard::read_with_cancel(path, args, 4096, cancelled).map_err(|_| unavailable())?;
    if output.truncated {
        return Err(unavailable());
    }
    Ok(output.bytes)
}

pub(crate) fn format(raw: &[u8]) -> Result<(bool, usize), GitError> {
    // Older rev-parse echoes an unknown flag verbatim. It predates
    // reftable support. Never retry a failed lookup as an empty result.
    let mut lines = raw
        .strip_suffix(b"\n")
        .ok_or_else(unavailable)?
        .split(|b| *b == b'\n');
    let table = match lines.next() {
        Some(b"files" | b"--show-ref-format") => false,
        Some(b"reftable") => true,
        _ => return Err(unavailable()),
    };
    let width = match lines.next() {
        Some(b"sha1" | b"--show-object-format=storage") => 40,
        Some(b"sha256") => 64,
        _ => return Err(unavailable()),
    };
    if lines.next().is_some() {
        return Err(unavailable());
    }
    Ok((table, width))
}

#[derive(Default)]
struct Heads {
    pick: Option<Vec<u8>>,
    revert: Option<Vec<u8>>,
    rebase: Option<Vec<u8>>,
}

fn heads(dir: &File, path: &Path, table: bool) -> Result<Heads, GitError> {
    let mut heads = Heads {
        pick: marker(dir, "CHERRY_PICK_HEAD", 128)?,
        revert: marker(dir, "REVERT_HEAD", 128)?,
        rebase: marker(dir, "REBASE_HEAD", 128)?,
    };
    if !table {
        return Ok(heads);
    }
    if heads.pick.is_some() || heads.revert.is_some() || heads.rebase.is_some() {
        return Err(unavailable());
    }
    // A branch of the same name can fool rev-parse --verify. Request
    // only exact root refs on the backend where they aren't loose files.
    let raw = git(
        path,
        &[
            "for-each-ref",
            "--include-root-refs",
            "--format=%(refname)%00%(objectname)",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "REBASE_HEAD",
        ],
    )?;
    for line in raw.split_inclusive(|b| *b == b'\n') {
        let mut fields = line.splitn(2, |b| *b == 0);
        let slot = match fields.next() {
            Some(b"CHERRY_PICK_HEAD") => &mut heads.pick,
            Some(b"REVERT_HEAD") => &mut heads.revert,
            Some(b"REBASE_HEAD") => &mut heads.rebase,
            _ => return Err(unavailable()),
        };
        let value = fields.next().ok_or_else(unavailable)?;
        if !value.ends_with(b"\n") || slot.replace(value.to_vec()).is_some() {
            return Err(unavailable());
        }
    }
    Ok(heads)
}

pub(crate) fn oid(bytes: &[u8], width: usize) -> Option<String> {
    let id = str::from_utf8(bytes).ok()?;
    (id.len() == width && is_commit_sha(id) && !bytes.iter().all(|b| *b == b'0'))
        .then(|| id.to_owned())
}

fn counter(raw: &[u8]) -> Option<u32> {
    let digits = raw.strip_suffix(b"\n").unwrap_or(raw);
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    str::from_utf8(digits).ok()?.parse().ok()
}

fn progress(dir: &File, current: &str, end: &str) -> Result<Option<Progress>, GitError> {
    let step = marker(dir, current, 32)?.as_deref().and_then(counter);
    let total = marker(dir, end, 32)?.as_deref().and_then(counter);
    Ok(match (step, total) {
        (Some(step), Some(total)) if step > 0 && step <= total => Some(Progress { step, total }),
        _ => None,
    })
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Verb {
    Pick,
    Revert,
}

// A manual commit can leave the completed item first in todo. Its
// abbreviated OID and the number of lines describe neither HEAD nor progress.
fn sequence(raw: &[u8], width: usize) -> Result<Verb, Operation> {
    let mut verb = None;
    for line in raw.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let mut fields = line.split(|b| *b == b' ');
        let item = match fields.next() {
            Some(b"pick") => Verb::Pick,
            Some(b"revert") => Verb::Revert,
            _ => return Err(Operation::Incomplete),
        };
        let id = fields.next().ok_or(Operation::Incomplete)?;
        if !(4..=width).contains(&id.len()) || !id.iter().all(u8::is_ascii_hexdigit) {
            return Err(Operation::Incomplete);
        }
        if verb.replace(item).is_some_and(|v| v != item) {
            return Err(Operation::Ambiguous);
        }
    }
    verb.ok_or(Operation::Incomplete)
}

// Apple Git 2.39.5 can leave REBASE_HEAD after successfully returning to
// the branch. Neither it nor a later ordinary commit implies a pending
// rebase. Never clear Git's ref or infer completion for detached HEAD.
fn residual_rebase(dir: &File, path: &Path, commit: &str) -> Result<bool, GitError> {
    for name in [
        "MERGE_MSG",
        "MERGE_MODE",
        "AUTO_MERGE",
        "MERGE_AUTOSTASH",
        "SQUASH_MSG",
    ] {
        if exists(dir, name, Kind::File)? {
            return Ok(false);
        }
    }
    Ok(crate::repo::current_branch_bytes(path)?.is_some()
        && crate::repo::head_commit(path)?.is_some()
        && git(path, &["cat-file", "-t", commit]).as_deref().ok() == Some(b"commit\n")
        && git(path, &["ls-files", "-u", "-z"]).is_ok_and(|bytes| bytes.is_empty()))
}

pub(crate) fn storage(path: &Path) -> Result<(bool, usize), GitError> {
    storage_with_cancel(path, None)
}

fn storage_with_cancel(
    path: &Path,
    cancelled: Option<&AtomicBool>,
) -> Result<(bool, usize), GitError> {
    format(&git_with_cancel(
        path,
        &[
            "rev-parse",
            "--show-ref-format",
            "--show-object-format=storage",
        ],
        cancelled,
    )?)
}

fn inspect(dir: &File, path: &Path) -> Result<Operation, GitError> {
    use Operation::{Ambiguous, Incomplete};

    let (table, width) = storage(path)?;
    let heads = heads(dir, path, table)?;
    let merge = marker(dir, "MERGE_HEAD", 64 * 1024)?;
    let rebasing = exists(dir, "rebase-merge", Kind::Dir)?;
    let applying = exists(dir, "rebase-apply", Kind::Dir)?;
    let sequenced = exists(dir, "sequencer", Kind::Dir)?;
    let picking = heads.pick.is_some() || heads.revert.is_some() || sequenced;
    let active = [merge.is_some(), rebasing, applying, picking];
    if active.iter().filter(|v| **v).count() > 1 || heads.pick.is_some() && heads.revert.is_some() {
        return Ok(Ambiguous);
    }
    let single = |raw: &[u8]| oid(raw.strip_suffix(b"\n").unwrap_or(raw), width);
    if !rebasing && !applying && heads.rebase.is_some() {
        if picking || merge.is_some() {
            return Ok(Ambiguous);
        }
        if let Some(id) = heads.rebase.as_deref().and_then(single) {
            if residual_rebase(dir, path, &id)? {
                return Ok(Operation::None);
            }
        }
        return Ok(Incomplete);
    }
    if let Some(raw) = merge {
        let lines = raw.strip_suffix(b"\n").unwrap_or(&raw);
        let heads = lines
            .split(|b| *b == b'\n')
            .map(|line| oid(line, width))
            .collect::<Option<_>>();
        return Ok(heads.map_or(Incomplete, |heads| Operation::Merge { heads }));
    }
    if rebasing || applying {
        let (backend, progress) = if rebasing {
            (
                RebaseBackend::Merge,
                progress(dir, "rebase-merge/msgnum", "rebase-merge/end")?,
            )
        } else {
            (
                RebaseBackend::Apply,
                progress(dir, "rebase-apply/next", "rebase-apply/last")?,
            )
        };
        let Some(progress) = progress else {
            return Ok(Incomplete);
        };
        if applying {
            match (
                exists(dir, "rebase-apply/applying", Kind::File)?,
                exists(dir, "rebase-apply/rebasing", Kind::File)?,
            ) {
                (true, false) if heads.rebase.is_none() => return Ok(Operation::Am { progress }),
                (true, false) | (true, true) => return Ok(Ambiguous),
                (false, false) => return Ok(Incomplete),
                (false, true) => {}
            }
        }
        let head = heads.rebase.as_deref().and_then(single);
        if heads.rebase.is_some() && head.is_none() {
            return Ok(Incomplete);
        }
        let destination = match backend {
            RebaseBackend::Merge => "rebase-merge/onto",
            RebaseBackend::Apply => "rebase-apply/onto",
        };
        let onto = marker(dir, destination, 128)?.as_deref().and_then(single);
        return Ok(Operation::Rebase {
            backend,
            progress,
            head,
            onto,
        });
    }
    if !picking {
        return Ok(Operation::None);
    }
    let mut verb = heads
        .pick
        .as_ref()
        .map(|_| Verb::Pick)
        .or_else(|| heads.revert.as_ref().map(|_| Verb::Revert));
    if sequenced {
        let Some(todo) = marker(dir, "sequencer/todo", 1024 * 1024)? else {
            return Ok(Incomplete);
        };
        let item = match sequence(&todo, width) {
            Ok(item) => item,
            Err(state) => return Ok(state),
        };
        if verb.replace(item).is_some_and(|v| v != item) {
            return Ok(Ambiguous);
        }
    }
    let raw = heads.pick.or(heads.revert);
    let head = raw.as_deref().and_then(single);
    if raw.is_some() && head.is_none() {
        return Ok(Incomplete);
    }
    Ok(match verb {
        Some(Verb::Pick) => Operation::CherryPick { head, sequenced },
        Some(Verb::Revert) => Operation::Revert { head, sequenced },
        None => Incomplete,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognize_the_literal_flag_echoed_by_older_git() {
        assert_eq!(format(b"--show-ref-format\nsha1\n").unwrap(), (false, 40));
        assert_eq!(format(b"--show-ref-format\nsha256\n").unwrap(), (false, 64));
        assert_eq!(format(b"reftable\nsha256\n").unwrap(), (true, 64));
        assert!(format(b"new-format\nsha1\n").is_err());
        assert!(format(b"files\n").is_err());
        assert!(format(b"files\nsha1\nextra\n").is_err());
    }
}
