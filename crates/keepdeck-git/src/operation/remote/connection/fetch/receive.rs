//! Only the fetch command has a transport. Inspection of the received
//! objects and names uses the scratch repository's local-only commands.
use super::super::objects;
use super::{Error, Scratch, Tips, MAX_BYTES, MAX_REFS};
use crate::{operation, trusted};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use Error::*;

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
    objects::space(root)?;
    transfer(git, objects::FILE_BYTES, cancelled, deadline)?;
    objects::disk(root, cancelled, deadline)?;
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
    objects::verify(scratch, None, cancelled, deadline)?;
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
