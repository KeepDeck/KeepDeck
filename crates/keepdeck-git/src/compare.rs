//! A complete raw diff from one actual parent (or from the empty tree).
//! The caller owns checkout access and the lifetime of the selection.
use crate::{cmd::run_git_cancellable, head::is_commit_sha, GitError};
use std::ffi::OsStr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
pub mod range;

pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_CHANGES: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Added,
    Deleted,
    Modified,
    TypeChanged,
    Renamed,
    Copied,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Side {
    pub path: Vec<u8>,
    pub mode: u32,
    pub oid: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub kind: Kind,
    pub score: Option<u8>,
    pub before: Option<Side>,
    pub after: Option<Side>,
}

fn invalid() -> GitError {
    GitError::InvalidInput("compare".into())
}

// Preserve resource limits across parsing and Git reads. The legacy
// parent-only API still exposes GitError, while ranges distinguish limits.
enum ReadError {
    Git(GitError),
    TooLarge,
}

impl From<GitError> for ReadError {
    fn from(error: GitError) -> Self {
        Self::Git(error)
    }
}

impl From<ReadError> for GitError {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::Git(error) => error,
            ReadError::TooLarge => invalid(),
        }
    }
}

fn output(dir: &Path, args: &[&str], cancelled: &AtomicBool) -> Result<Vec<u8>, ReadError> {
    let result = run_git_cancellable(dir, args.iter().map(OsStr::new), MAX_BYTES, Some(cancelled))?;
    if result.truncated {
        return Err(ReadError::TooLarge);
    }
    Ok(result.bytes)
}

fn oid(bytes: &[u8], width: usize) -> Result<&str, GitError> {
    let value = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    if value.len() != width || !is_commit_sha(value) {
        return Err(invalid());
    }
    Ok(value)
}

// Git's revision walk omits parents at a shallow boundary. Read the
// unmodified object, stopping before the message (which can say "parent").
fn verify_parent(bytes: &[u8], width: usize, parent: Option<&str>) -> Result<(), GitError> {
    let mut lines = bytes.split(|b| *b == b'\n');
    let tree = lines
        .next()
        .and_then(|line| line.strip_prefix(b"tree "))
        .ok_or_else(invalid)?;
    oid(tree, width)?;
    let mut has_parent = false;
    let mut found = false;
    for line in lines {
        if line.is_empty() {
            return if found || (!has_parent && parent.is_none()) {
                Ok(())
            } else {
                Err(invalid())
            };
        }
        if let Some(raw) = line.strip_prefix(b"parent ") {
            let actual = oid(raw, width)?;
            has_parent = true;
            found |= parent.is_some_and(|wanted| wanted.eq_ignore_ascii_case(actual));
        }
    }
    Err(invalid())
}

/// Supply full commit object IDs. None is valid only for a root commit.
pub fn read(
    dir: &Path,
    commit: &str,
    parent: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<Vec<Change>, GitError> {
    Ok(parent_diff(dir, commit, parent, cancelled)?.2)
}

fn parent_diff(
    dir: &Path,
    commit: &str,
    parent: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<(String, &'static str, Vec<Change>), ReadError> {
    if !is_commit_sha(commit)
        || parent.is_some_and(|p| p.len() != commit.len() || !is_commit_sha(p))
    {
        return Err(invalid().into());
    }
    // cat-file commit by itself would peel an annotated tag.
    if output(dir, &["cat-file", "-t", commit], cancelled)? != b"commit\n" {
        return Err(invalid().into());
    }
    verify_parent(
        &output(dir, &["cat-file", "commit", commit], cancelled)?,
        commit.len(),
        parent,
    )?;
    let empty;
    let base = match parent {
        Some(id) => id,
        None => {
            // Null stdin, no write. The empty tree depends on the object format.
            empty = output(dir, &["hash-object", "-t", "tree", "--stdin"], cancelled)?;
            oid(empty.strip_suffix(b"\n").ok_or_else(invalid)?, commit.len())?
        }
    };
    // Ordinary -C includes renames and considers only changed sources.
    // Scanning unchanged files would walk the whole tree even for one edit.
    let diff = |detection: &str| raw(dir, base, commit, detection, cancelled);
    let (detection, bytes) = match diff(COPIES) {
        // Similarity needs file data that may be absent from a partial clone.
        // A raw add/delete pair still describes both sides without the blobs.
        Err(ReadError::Git(GitError::Command {
            status: Some(_), ..
        })) => ("--no-renames", diff("--no-renames")?),
        result => (COPIES, result?),
    };
    Ok((
        base.into(),
        detection,
        parse(&bytes, commit.len(), cancelled)?,
    ))
}

// Exact path changes for resolve-undo. With no explicit base, Git compares
// a replayed commit to its parent (or the empty tree for a root commit).
#[cfg(unix)]
pub(crate) fn paths(dir: &Path, base: Option<&str>, commit: &str) -> Result<Vec<Change>, GitError> {
    paths_with_cancel(dir, base, commit, &AtomicBool::new(false))
}

#[cfg(unix)]
pub(crate) fn paths_with_cancel(
    dir: &Path,
    base: Option<&str>,
    commit: &str,
    cancelled: &AtomicBool,
) -> Result<Vec<Change>, GitError> {
    let bytes = raw(
        dir,
        base.unwrap_or("--root"),
        commit,
        "--no-renames",
        cancelled,
    )?;
    parse(&bytes, commit.len(), cancelled).map_err(Into::into)
}

fn raw(
    dir: &Path,
    base: &str,
    commit: &str,
    detection: &str,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, ReadError> {
    output(dir, &diff_args(base, commit, detection, false), cancelled)
}

const COPIES: &str = "--find-copies=50%";

fn diff_args<'a>(base: &'a str, target: &'a str, detection: &'a str, patch: bool) -> Vec<&'a str> {
    let mut args = vec![
        "diff-tree",
        "--no-commit-id",
        "-r",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=none",
        "--no-relative",
        detection,
        "-l256",
    ];
    if patch {
        args.extend([
            "--patch",
            "--binary",
            "--full-index",
            "--no-color",
            "--submodule=short",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ]);
    } else {
        args.extend(["--raw", "-z", "--no-abbrev"]);
    }
    args.extend([base, target, "--"]);
    args
}

fn side(path: &[u8], mode: &str, id: &str, width: usize) -> Result<Option<Side>, GitError> {
    let id = oid(id.as_bytes(), width)?;
    let absent = id.bytes().all(|b| b == b'0');
    if mode == "000000" && absent {
        return Ok(None);
    }
    if absent || !matches!(mode, "100644" | "100755" | "120000" | "160000") {
        return Err(invalid());
    }
    Ok(Some(Side {
        path: path.into(),
        mode: u32::from_str_radix(mode, 8).map_err(|_| invalid())?,
        oid: id.into(),
    }))
}

fn status(code: &str) -> Result<(Kind, Option<u8>), GitError> {
    Ok(match code {
        "A" => (Kind::Added, None),
        "D" => (Kind::Deleted, None),
        "M" => (Kind::Modified, None),
        "T" => (Kind::TypeChanged, None),
        _ => {
            let kind = match code.as_bytes().first() {
                Some(b'R') => Kind::Renamed,
                Some(b'C') => Kind::Copied,
                _ => return Err(invalid()),
            };
            let score = code[1..]
                .parse::<u8>()
                .ok()
                .filter(|n| *n <= 100)
                .ok_or_else(invalid)?;
            (kind, Some(score))
        }
    })
}

fn parse(bytes: &[u8], width: usize, cancelled: &AtomicBool) -> Result<Vec<Change>, ReadError> {
    let mut changes = Vec::new();
    if bytes.is_empty() {
        return Ok(changes);
    }
    let mut fields = bytes
        .strip_suffix(&[0])
        .ok_or_else(invalid)?
        .split(|b| *b == 0);
    while let Some(header) = fields.next() {
        if cancelled.load(Ordering::Acquire) {
            return Err(GitError::Spawn(std::io::ErrorKind::Interrupted.into()).into());
        }
        if changes.len() == MAX_CHANGES {
            return Err(ReadError::TooLarge);
        }
        let header = header.strip_prefix(b":").ok_or_else(invalid)?;
        let mut parts = std::str::from_utf8(header)
            .map_err(|_| invalid())?
            .split(' ');
        let mut field = || parts.next().ok_or_else(invalid);
        let (old_mode, new_mode, old_id, new_id) = (field()?, field()?, field()?, field()?);
        let (kind, score) = status(field()?)?;
        if parts.next().is_some() {
            return Err(invalid().into());
        }
        let mut path = || {
            fields
                .next()
                .filter(|name| {
                    name.split(|b| *b == b'/')
                        .all(|part| !matches!(part, b"" | b"." | b".."))
                })
                .ok_or_else(invalid)
        };
        let old = path()?;
        let new = if score.is_some() { path()? } else { old };
        let before = side(old, old_mode, old_id, width)?;
        let after = side(new, new_mode, new_id, width)?;
        if before.is_none() != (kind == Kind::Added) || after.is_none() != (kind == Kind::Deleted) {
            return Err(invalid().into());
        }
        changes.push(Change {
            kind,
            score,
            before,
            after,
        });
    }
    Ok(changes)
}
