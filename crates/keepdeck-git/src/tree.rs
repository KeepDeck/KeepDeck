//! Immutable directory listings and exact file lookups by commit and byte path.
use crate::{cmd::run_git_cancellable, head::is_commit_sha, GitError};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;

const LEVEL_BYTES: usize = 16 * 1024 * 1024;
const PATH_BYTES: usize = 16 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Kind {
    Blob,
    Tree,
    Commit,
}

#[derive(Debug)]
pub struct Entry {
    pub name: Vec<u8>,
    pub mode: u32,
    pub kind: Kind,
    pub oid: String,
    pub size: Option<u64>,
}

pub struct Listing {
    pub commit: String,
    pub tree: String,
    bytes: Vec<u8>,
    offset: usize,
}

fn invalid() -> GitError {
    GitError::InvalidInput("tree".into())
}

fn read(
    dir: &Path,
    args: &[&OsStr],
    cap: usize,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, GitError> {
    let command = std::iter::once(OsStr::new("--literal-pathspecs")).chain(args.iter().copied());
    let output = run_git_cancellable(dir, command, cap, Some(cancelled))?;
    if output.truncated {
        return Err(invalid());
    }
    Ok(output.bytes)
}

fn peel(dir: &Path, oid: &str, kind: &str, cancelled: &AtomicBool) -> Result<String, GitError> {
    if !is_commit_sha(oid) {
        return Err(invalid());
    }
    let spec = format!("{oid}^{{{kind}}}");
    let bytes = read(
        dir,
        &["rev-parse".as_ref(), "--verify".as_ref(), spec.as_ref()],
        128,
        cancelled,
    )?;
    let value = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.strip_suffix('\n'))
        .ok_or_else(invalid)?;
    // A SHA-1 length prefix in a SHA-256 repository may resolve unambiguously.
    if value.len() != oid.len() || !is_commit_sha(value) {
        return Err(invalid());
    }
    Ok(value.into())
}

fn component(name: &[u8]) -> bool {
    !matches!(name, b"" | b"." | b"..") && !name.contains(&0)
}

// History may start at a deletion, where the path has no entry.
pub(crate) fn file_commit(
    dir: &Path,
    oid: &str,
    path: &[u8],
    cancelled: &AtomicBool,
) -> Result<String, GitError> {
    let (commit, entry) = lookup(dir, oid, path, cancelled)?;
    if entry.is_some_and(|e| e.kind == Kind::Tree) {
        return Err(invalid());
    }
    Ok(commit)
}

// Read the entry from its parent without opening the object it names.
fn lookup(
    dir: &Path,
    oid: &str,
    path: &[u8],
    cancelled: &AtomicBool,
) -> Result<(String, Option<Entry>), GitError> {
    if path.len() > PATH_BYTES || !path.split(|b| *b == b'/').all(component) {
        return Err(invalid());
    }
    let commit = peel(dir, oid, "commit", cancelled)?;
    let record = read(
        dir,
        &[
            "ls-tree".as_ref(),
            "-z".as_ref(),
            "--full-tree".as_ref(),
            commit.as_ref(),
            "--".as_ref(),
            OsStr::from_bytes(path),
        ],
        PATH_BYTES + 128,
        cancelled,
    )?;
    if record.is_empty() {
        return Ok((commit, None));
    }
    let entry = parse(record.strip_suffix(&[0]).ok_or_else(invalid)?, commit.len())?;
    if entry.name != path {
        return Err(invalid());
    }
    Ok((commit, Some(entry)))
}

/// Return a blob, symlink or gitlink without following it. The entry carries
/// the full repository-relative path. No blob size or content is requested.
pub fn file(dir: &Path, oid: &str, path: &[u8], cancelled: &AtomicBool) -> Result<Entry, GitError> {
    let (_, entry) = lookup(dir, oid, path, cancelled)?;
    let entry = entry.ok_or_else(invalid)?;
    match entry.kind {
        Kind::Blob | Kind::Commit => Ok(entry),
        Kind::Tree => Err(invalid()),
    }
}

/// Empty path selects the root. Resolve the commit first, since ^{tree} alone
/// would also admit a tree object or a tag pointing directly to one.
pub fn open(
    dir: &Path,
    oid: &str,
    path: &[u8],
    cancelled: &AtomicBool,
) -> Result<Listing, GitError> {
    let (commit, tree) = if path.is_empty() {
        let commit = peel(dir, oid, "commit", cancelled)?;
        let tree = peel(dir, &commit, "tree", cancelled)?;
        (commit, tree)
    } else {
        let (commit, entry) = lookup(dir, oid, path, cancelled)?;
        let entry = entry.ok_or_else(invalid)?;
        if entry.kind != Kind::Tree {
            return Err(invalid());
        }
        (commit, entry.oid)
    };
    let bytes = match read(
        dir,
        &[
            "ls-tree".as_ref(),
            "-z".as_ref(),
            "--long".as_ref(),
            tree.as_ref(),
            "--".as_ref(),
        ],
        LEVEL_BYTES,
        cancelled,
    ) {
        // Older Git exits on the first missing size in a partial clone.
        // Retry only that command failure, never a limit, timeout or signal.
        Err(GitError::Command {
            status: Some(_), ..
        }) => read(
            dir,
            &[
                "ls-tree".as_ref(),
                "-z".as_ref(),
                tree.as_ref(),
                "--".as_ref(),
            ],
            LEVEL_BYTES,
            cancelled,
        )?,
        result => result?,
    };
    Ok(Listing {
        commit,
        tree,
        bytes,
        offset: 0,
    })
}

impl Iterator for Listing {
    type Item = Result<Entry, GitError>;

    fn next(&mut self) -> Option<Self::Item> {
        let rest = &self.bytes[self.offset..];
        if rest.is_empty() {
            return None;
        }
        let Some(end) = rest.iter().position(|b| *b == 0) else {
            self.offset = self.bytes.len();
            return Some(Err(invalid()));
        };
        self.offset += end + 1;
        Some(parse(&rest[..end], self.tree.len()).and_then(|entry| {
            if !component(&entry.name) || entry.name.contains(&b'/') {
                return Err(invalid());
            }
            Ok(entry)
        }))
    }
}

fn parse(record: &[u8], oid_len: usize) -> Result<Entry, GitError> {
    let tab = record
        .iter()
        .position(|b| *b == b'\t')
        .ok_or_else(invalid)?;
    let name = &record[tab + 1..];
    if name.len() > PATH_BYTES {
        return Err(invalid());
    }
    let mut fields = std::str::from_utf8(&record[..tab])
        .map_err(|_| invalid())?
        .split_ascii_whitespace();
    let mode = u32::from_str_radix(fields.next().ok_or_else(invalid)?, 8).map_err(|_| invalid())?;
    let kind = fields.next().ok_or_else(invalid)?;
    let oid = fields.next().ok_or_else(invalid)?;
    let size = fields.next();
    if fields.next().is_some() || oid.len() != oid_len || !is_commit_sha(oid) {
        return Err(invalid());
    }
    let (kind, size) = match (mode, kind, size) {
        (0o040000, "tree", Some("-") | None) => (Kind::Tree, None),
        (0o160000, "commit", Some("-") | None) => (Kind::Commit, None),
        (0o100644 | 0o100755 | 0o120000, "blob", size) => {
            let size = match size {
                Some("BAD") | None => None,
                Some(n) => Some(n.parse().map_err(|_| invalid())?),
            };
            (Kind::Blob, size)
        }
        _ => return Err(invalid()),
    };
    Ok(Entry {
        name: name.into(),
        mode,
        kind,
        oid: oid.into(),
        size,
    })
}
