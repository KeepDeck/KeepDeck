//! Only the fetch command has a transport. Inspection of the received
//! objects and names uses the scratch repository's local-only commands.
use super::{check, Error, Scratch, Tips, MAX_BYTES, MAX_REFS};
use crate::{operation, trusted};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use Error::*;

pub(super) const FILE_BYTES: u64 = 128 * 1024 * 1024;
const DISK_BYTES: u64 = 2 * FILE_BYTES;
const LOGICAL_BYTES: u64 = 1024 * 1024 * 1024;
const OBJECTS: usize = 200_000;

pub(super) fn space(path: &Path) -> Result<(), Error> {
    let disk = rustix::fs::statfs(path).map_err(|_| Unavailable)?;
    let free = disk.f_bavail.saturating_mul(disk.f_bsize as u64);
    if free < DISK_BYTES {
        return Err(Limit);
    }
    Ok(())
}

// The child enforces a hard per-file ceiling. Check the aggregate size
// and shape before retaining a plan, including pack indexes and loose refs.
fn disk(root: &Path, cancelled: &AtomicBool, deadline: Instant) -> Result<(), Error> {
    let mut pending = vec![root.to_owned()];
    let mut bytes = 0u64;
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).map_err(|_| Unavailable)? {
            check(cancelled, deadline)?;
            count += 1;
            if count > 32768 {
                return Err(Limit);
            }
            let path = entry.map_err(|_| Unavailable)?.path();
            let meta = path.symlink_metadata().map_err(|_| Unavailable)?;
            if meta.is_dir() {
                pending.push(path);
            } else if meta.is_file() {
                bytes = bytes.saturating_add(meta.len());
                if bytes > DISK_BYTES || meta.len() > FILE_BYTES {
                    return Err(Limit);
                }
            } else {
                return Err(Unsupported);
            }
        }
    }
    Ok(())
}

pub(super) fn transfer(
    mut git: Command,
    file_bytes: u64,
    cancelled: &AtomicBool,
    deadline: Instant,
) -> Result<(), Error> {
    trusted::limit_file(&mut git, file_bytes);
    git.args([
        "-c",
        "fetch.unpackLimit=1",
        "-c",
        "fetch.fsckObjects=true",
        "-c",
        "pack.threads=1",
        "fetch",
        "--quiet",
        "--atomic",
        "--no-tags",
        "--no-write-fetch-head",
        "--no-recurse-submodules",
        "--no-auto-maintenance",
        "--no-write-commit-graph",
        // Let Git record shallow boundaries so we can refuse an incomplete
        // history instead of silently omitting the affected branches.
        "--update-shallow",
        "--refmap=",
        "peer",
        "refs/heads/*:refs/kd/in/*",
    ]);
    trusted::run_until(git, Stdio::null(), 1024, cancelled, deadline)?;
    Ok(())
}

pub(super) fn heads(
    scratch: &Scratch,
    git: Command,
    width: usize,
    cancelled: &AtomicBool,
    deadline: Instant,
) -> Result<Tips, Error> {
    let root = scratch.root();
    space(root)?;
    transfer(git, FILE_BYTES, cancelled, deadline)?;
    disk(root, cancelled, deadline)?;
    if root.join("shallow").try_exists().map_err(|_| Unavailable)? {
        return Err(Unsupported);
    }
    let local = |args: &[&str], cap| {
        let mut git = scratch.git();
        git.args(args);
        trusted::run_until(git, Stdio::null(), cap, cancelled, deadline).map_err(Error::from)
    };
    let refs = local(
        &[
            "for-each-ref",
            "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)",
        ],
        MAX_BYTES,
    )?;
    let tips = parse(&refs, width)?;
    let sizes = local(
        &[
            "cat-file",
            "--batch-all-objects",
            "--unordered",
            "--batch-check=%(objectsize)",
        ],
        OBJECTS * 21,
    )?;
    inventory(&sizes)?;
    local(
        &[
            "fsck",
            "--strict",
            "--full",
            "--no-reflogs",
            "--no-dangling",
            "--no-progress",
        ],
        1024,
    )?;
    Ok(tips)
}

fn parse(raw: &[u8], width: usize) -> Result<Tips, Error> {
    let mut tips = Tips::new();
    for row in std::str::from_utf8(raw)
        .map_err(|_| Unsupported)?
        .split_inclusive('\n')
    {
        if tips.len() >= MAX_REFS {
            return Err(Limit);
        }
        let row = row.strip_suffix("\tcommit\t\n").ok_or(Unsupported)?;
        let (reference, id) = row.split_once('\t').ok_or(Failed)?;
        let name = reference.strip_prefix("refs/kd/in/").ok_or(Unsupported)?;
        let oid = operation::oid(id.as_bytes(), width).ok_or(Unsupported)?;
        if name.is_empty()
            || name.len() > 4096
            || name.chars().any(char::is_control)
            || tips.insert(name.to_owned(), oid).is_some()
        {
            return Err(Unsupported);
        }
    }
    Ok(tips)
}

fn inventory(raw: &[u8]) -> Result<(), Error> {
    let mut total = 0u64;
    for (n, line) in std::str::from_utf8(raw)
        .map_err(|_| Failed)?
        .split_inclusive('\n')
        .enumerate()
    {
        let size = line
            .strip_suffix('\n')
            .ok_or(Failed)?
            .parse::<u64>()
            .map_err(|_| Failed)?;
        total = total.saturating_add(size);
        if n >= OBJECTS || total > LOGICAL_BYTES {
            return Err(Limit);
        }
    }
    Ok(())
}
