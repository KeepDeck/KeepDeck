//! One file's content as git stores it — at a revision, or in the index.
//!
//! The other half of a diff: a unified diff carries only its hunks, and a
//! reader that wants the lines between them (a highlighter's grammar state,
//! say) needs the whole file on each side. The working tree's side is a plain
//! file read; these are the sides only git can produce.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::cmd::{run_git, run_git_cancellable, run_git_capped_bytes};

pub use crate::cmd::CappedBytes;
use crate::error::GitError;

/// How much of one stored file crosses into the webview — the diff's cap, for
/// the same reason (a generated file can be hundreds of megabytes).
pub const BLOB_MAX_BYTES: usize = 1024 * 1024;

/// One complete side of a comparison. Never pass a prefix off as a file.
#[derive(Debug, PartialEq, Eq)]
pub enum Body {
    Bytes(Vec<u8>),
    TooLarge { size: u64 },
    Symlink,
    Gitlink,
}

/// Read a blob selected by a tree or index entry. Replacement refs must
/// not change either the size check or the bytes named by the entry.
pub fn read_oid(
    repo: &Path,
    oid: &str,
    mode: u32,
    cancelled: &AtomicBool,
) -> Result<Body, GitError> {
    let invalid = || GitError::InvalidInput("invalid Git blob".into());
    if !crate::head::is_commit_sha(oid) {
        return Err(invalid());
    }
    match mode {
        0o160000 => return Ok(Body::Gitlink),
        0o120000 => return Ok(Body::Symlink),
        0o100644 | 0o100755 => {}
        _ => return Err(invalid()),
    }
    let cat = |arg: &str, limit| {
        let out = run_git_cancellable(
            repo,
            [
                "--no-optional-locks",
                "--no-replace-objects",
                "cat-file",
                arg,
                oid,
            ],
            limit,
            cancelled,
        )?;
        if out.truncated {
            return Err(invalid());
        }
        Ok(out.bytes)
    };
    if cat("-t", 16)? != b"blob\n" {
        return Err(invalid());
    }
    let size = cat("-s", 32)?;
    let size = std::str::from_utf8(&size)
        .ok()
        .and_then(|line| line.strip_suffix('\n'))
        .and_then(|digits| digits.parse::<u64>().ok())
        .ok_or_else(invalid)?;
    if size > BLOB_MAX_BYTES as u64 {
        return Ok(Body::TooLarge { size });
    }
    let bytes = cat("blob", size as usize)?;
    if bytes.len() as u64 != size {
        return Err(invalid());
    }
    Ok(Body::Bytes(bytes))
}

/// `path`'s content at `rev`, or in the index when `rev` is `None`, capped at
/// [`BLOB_MAX_BYTES`] (whole lines). `Ok(None)` when there is no such file
/// there — added after `rev`, deleted from the index, a revision that names
/// no commit. Every other failure is an error, not an absence. The bytes come
/// back undecoded: whether they are text is the reader's judgement.
///
/// The bytes are the stored blob: `cat-file` applies no textconv, no smudge
/// filter and no end-of-line conversion — the same normalized content a
/// `git diff` of that side shows.
pub fn file_at(
    repo: &Path,
    path: &str,
    rev: Option<&str>,
) -> Result<Option<CappedBytes>, GitError> {
    let spec = match rev {
        // `rev-parse` takes options up to the first non-option, and a
        // revision spelled `--output=…` must never be read as one.
        // An empty one would read `:path` — the index — while the caller
        // asked for a revision.
        Some(rev) if rev.is_empty() || rev.starts_with('-') => {
            return Err(GitError::InvalidInput(format!("not a revision: {rev:?}")))
        }
        // Without ./ both forms look up the name at the worktree root,
        // even when git -C and the diff refer to a subfolder.
        Some(rev) => format!("{rev}:./{path}"),
        None => format!(":./{path}"),
    };
    let Some(oid) = resolve_blob(repo, &spec)? else {
        return Ok(None);
    };
    run_git_capped_bytes(
        repo,
        ["--no-optional-locks", "cat-file", "blob", oid.as_str()],
        BLOB_MAX_BYTES,
    )
    .map(Some)
}

/// The object id `spec` names, or `None` when it names nothing. `--quiet`
/// makes a miss a silent exit 1, which is the one failure that means
/// "absent"; anything git says on stderr is a real error.
fn resolve_blob(repo: &Path, spec: &str) -> Result<Option<String>, GitError> {
    match run_git(
        repo,
        [
            "--no-optional-locks",
            "rev-parse",
            "--verify",
            "--quiet",
            spec,
        ],
    ) {
        Ok(out) => Ok(Some(out.trim().to_string())),
        Err(GitError::Command {
            status: Some(1),
            stderr,
            ..
        }) if stderr.is_empty() => Ok(None),
        Err(e) => Err(e),
    }
}
