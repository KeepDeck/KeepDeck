//! Bounded, local recovery history. Git's revision walk skips missing objects
//! and cannot report the old side of the first surviving reflog record.
use crate::{checkout::Checkout, cmd, operation, refs, GitError};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, stat_of, Kind, Stat};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const BYTES: usize = 256 * 1024;
const ROWS: usize = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Invalid,
    Changed,
    Unsupported,
    Unavailable,
    Cancelled,
}

use Error::*;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Reason {
    Commit,
    Amend,
    Checkout,
    Reset,
    Rebase,
    Merge,
    CherryPick,
    Revert,
    Pull,
    Fetch,
    Branch,
    Other,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Entry {
    pub previous: Option<String>,
    pub previous_available: bool,
    /// An all-zero new side records removal and is never a commit target.
    pub oid: String,
    /// The exact object is a local commit. No reachability is implied.
    pub available: bool,
    pub author: Option<String>,
    /// Reflog time in Unix seconds, independent of the commit's author date.
    pub timestamp: i64,
    pub reason: Reason,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub truncated: bool,
}

// A subject can include URLs with credentials, command arguments, or
// arbitrary content supplied to update-ref -m. Never return free text.
fn reason(message: &[u8]) -> Reason {
    if message.starts_with(b"commit (amend):") {
        return Reason::Amend;
    }
    match message.split(|b| matches!(b, b' ' | b':')).next() {
        Some(b"commit") => Reason::Commit,
        Some(b"checkout") => Reason::Checkout,
        Some(b"reset") => Reason::Reset,
        Some(b"rebase") => Reason::Rebase,
        Some(b"merge") => Reason::Merge,
        Some(b"cherry-pick") => Reason::CherryPick,
        Some(b"revert") => Reason::Revert,
        Some(b"pull") => Reason::Pull,
        Some(b"fetch") => Reason::Fetch,
        Some(b"branch") => Reason::Branch,
        _ => Reason::Other,
    }
}

fn author(raw: &[u8]) -> Option<String> {
    let name = std::str::from_utf8(raw).ok()?.trim();
    (name.len() <= 96
        && name.chars().any(char::is_alphabetic)
        && name
            .chars()
            .all(|c| c.is_alphabetic() || " .-'’".contains(c))
        && name.split(' ').all(|word| word.chars().count() <= 24))
    .then(|| name.to_owned())
}

pub(crate) fn parse(line: &[u8], width: usize) -> Option<Entry> {
    // The stash stack requires a real object on every new side.
    parse_record(line, width, false)
}

fn parse_record(line: &[u8], width: usize, allow_removal: bool) -> Option<Entry> {
    let null = |id: &[u8]| id.len() == width && id.iter().all(|&b| b == b'0');
    let mut fields = line.splitn(3, |b| *b == b' ');
    let old = fields.next()?;
    let previous = if null(old) {
        None
    } else {
        Some(operation::oid(old, width)?.to_ascii_lowercase())
    };
    // Renaming the checked-out branch can write two HEAD records,
    // old -> zero and zero -> new. Keep even a lone old side after expiry.
    let new = fields.next()?;
    let oid = if allow_removal && previous.is_some() && null(new) {
        "0".repeat(width)
    } else {
        operation::oid(new, width)?.to_ascii_lowercase()
    };
    let mut record = fields.next()?.splitn(2, |b| *b == b'\t');
    let mut identity = record.next()?.rsplitn(3, |b| *b == b' ');
    let zone = identity.next()?;
    if zone.len() != 5
        || !matches!(zone[0], b'+' | b'-')
        || !zone[1..].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let timestamp = std::str::from_utf8(identity.next()?).ok()?.parse().ok()?;
    let who = identity.next()?.strip_suffix(b">")?;
    let name = &who[..who.iter().position(|&b| b == b'<')?];
    Some(Entry {
        previous,
        previous_available: false,
        oid,
        available: false,
        author: author(name),
        timestamp,
        reason: reason(record.next().unwrap_or_default()),
    })
}

fn open_log(dir: &File, path: &Path) -> Result<Option<(File, Stat)>, Error> {
    let stamp = match stat_beneath(dir, path) {
        Ok(stat) if stat.kind == Kind::File => stat,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        _ => return Err(Unavailable),
    };
    let file = open_beneath(dir, path).map_err(|_| Changed)?;
    if stat_of(&file).ok() != Some(stamp) {
        return Err(Changed);
    }
    Ok(Some((file, stamp)))
}

/// Removing the checkout drops the whole private log, including the old
/// side of its oldest entry. A truncated page cannot establish safety.
pub(crate) fn private_commits(checkout: &Checkout) -> Result<BTreeSet<String>, Error> {
    const MAX_LOG: u64 = 16 * 1024 * 1024;
    let (table, width) = operation::storage(checkout.selected()).map_err(|_| Unavailable)?;
    if table {
        return Err(Unsupported);
    }
    let dir = open_dir(&checkout.layout().private).map_err(|_| Changed)?;
    let path = Path::new("logs/HEAD");
    let mut ids = BTreeSet::new();
    let Some((file, stamp)) = open_log(&dir, path)? else {
        return Ok(ids);
    };
    if stamp.len > MAX_LOG {
        return Err(Unsupported);
    }
    let mut bytes = vec![0; stamp.len as usize];
    file.read_exact_at(&mut bytes, 0).map_err(|_| Changed)?;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\n").ok_or(Changed)?;
        let entry = parse_record(line, width, true).ok_or(Unsupported)?;
        ids.extend(entry.previous);
        if !entry.oid.bytes().all(|b| b == b'0') {
            ids.insert(entry.oid);
        }
    }
    if stat_beneath(&dir, path).ok() != Some(stamp) {
        return Err(Changed);
    }
    Ok(ids)
}

fn tail(
    checkout: &Checkout,
    dir: &Path,
    path: &Path,
    width: usize,
    cancelled: &AtomicBool,
) -> Result<Page, Error> {
    let dir = open_dir(dir).map_err(|_| Changed)?;
    let mut page = Page {
        entries: Vec::new(),
        truncated: false,
    };
    let Some((file, stamp)) = open_log(&dir, path)? else {
        return Ok(page);
    };
    // One byte of overlap distinguishes a complete first row from a suffix.
    let offset = stamp.len.saturating_sub(BYTES as u64 + 1);
    let mut bytes = vec![0; (stamp.len - offset) as usize];
    file.read_exact_at(&mut bytes, offset)
        .map_err(|_| Changed)?;
    if bytes.is_empty() {
        return Ok(page);
    }
    if !bytes.ends_with(b"\n") {
        return Err(Changed);
    }
    let complete = if bytes.len() > BYTES {
        page.truncated = true;
        &bytes[bytes.iter().position(|&b| b == b'\n').ok_or(Changed)? + 1..]
    } else {
        &bytes[..]
    };
    for line in complete.rsplit(|b| *b == b'\n').skip(1) {
        if page.entries.len() == ROWS {
            page.truncated = true;
            break;
        }
        page.entries
            .push(parse_record(line, width, true).ok_or(Unavailable)?);
    }
    let ids = page
        .entries
        .iter()
        .flat_map(|e| std::iter::once(e.oid.as_str()).chain(e.previous.as_deref()))
        .filter(|id| !id.bytes().all(|b| b == b'0'));
    let commits = refs::peel(checkout.selected(), ids, Some(cancelled)).ok_or(Unavailable)?;
    let available = |id: &str| commits.get(id).is_some_and(|target| target == id);
    for entry in &mut page.entries {
        entry.available = available(&entry.oid);
        entry.previous_available = entry.previous.as_deref().is_some_and(available);
    }
    if stat_beneath(&dir, path).ok() != Some(stamp) {
        return Err(Changed);
    }
    Ok(page)
}

fn load(
    checkout: &Checkout,
    reference: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<Page, Error> {
    let root = checkout.selected();
    let layout = checkout.layout();
    let git = |args: &[&str]| {
        cmd::run_git_cancellable(root, args.iter().map(OsStr::new), 128, Some(cancelled))
    };
    if root != layout.root {
        return Err(Unsupported);
    }
    let (dir, name) = match reference {
        None => (&layout.private, "HEAD"),
        Some(name) => {
            if !name.starts_with("refs/heads/") || name.len() > 4096 || name.contains('\0') {
                return Err(Invalid);
            }
            match git(&["check-ref-format", name]) {
                Ok(_) => (&layout.common, name),
                Err(GitError::Command {
                    status: Some(1), ..
                }) => return Err(Invalid),
                Err(_) => return Err(Unavailable),
            }
        }
    };
    let format = git(&[
        "rev-parse",
        "--show-ref-format",
        "--show-object-format=storage",
    ])
    .map_err(|_| Unavailable)?;
    let (table, width) = operation::format(&format.bytes).map_err(|_| Unavailable)?;
    if table || format.truncated {
        return Err(Unsupported);
    }
    tail(
        checkout,
        dir,
        &Path::new("logs").join(name),
        width,
        cancelled,
    )
}

/// None selects this checkout's private HEAD. A branch is always a fully
/// qualified local ref, including when another worktree has it checked out.
pub fn read(
    checkout: &Checkout,
    reference: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<Page, Error> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Cancelled);
    }
    let verify = || {
        checkout
            .verify_with_cancel(Some(cancelled))
            .map_err(|_| Changed)
    };
    let result = verify()
        .and_then(|_| load(checkout, reference, cancelled))
        .and_then(|page| {
            verify()?;
            Ok(page)
        });
    if cancelled.load(Ordering::Acquire) {
        Err(Cancelled)
    } else {
        result
    }
}
