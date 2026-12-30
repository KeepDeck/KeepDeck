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
        "-c",
        "core.precomposeunicode=false",
        "fetch",
        "--quiet",
        "--atomic",
        "--no-tags",
        "--write-fetch-head",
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
    // FETCH_HEAD is the same transfer's record of the source names.
    // Do not retain its endpoint text in a prepared plan.
    let dir = keepdeck_fs::beneath::open_dir(root).map_err(|_| Unavailable)?;
    let received = operation::marker(&dir, "FETCH_HEAD", (8 * MAX_BYTES) as u64)
        .map_err(|_| Limit)?
        .ok_or(Unsupported)?;
    std::fs::remove_file(root.join("FETCH_HEAD")).map_err(|_| Unavailable)?;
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
            "-c",
            "core.precomposeunicode=false",
            "for-each-ref",
            "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)",
        ],
        MAX_BYTES,
    )?;
    let tips = parse(&refs, width)?;
    verify_sources(&received, &tips)?;
    objects::verify(scratch, None, cancelled, deadline)?;
    Ok(tips)
}

// A local ref store can merge directory spellings or normalize a leaf.
// Match every transferred (name, OID) exactly, independent of row order.
// A valid branch cannot contain the space in the closing delimiter.
fn verify_sources(received: &[u8], tips: &Tips) -> Result<(), Error> {
    let mut unmatched: std::collections::BTreeSet<_> = tips.keys().map(String::as_str).collect();
    for row in received.split_inclusive(|&b| b == b'\n') {
        let row = row.strip_suffix(b"\n").ok_or(Unsupported)?;
        let mut fields = row.splitn(3, |&b| b == b'\t');
        let oid = fields.next().ok_or(Unsupported)?;
        if !matches!(fields.next(), Some(b"" | b"not-for-merge")) {
            return Err(Unsupported);
        }
        let branch = fields.next().and_then(|s| s.strip_prefix(b"branch '")).ok_or(Unsupported)?;
        let end = branch.iter().position(|&b| b == b' ').ok_or(Unsupported)?;
        let name = branch[..end].strip_suffix(b"'").ok_or(Unsupported)?;
        let name = std::str::from_utf8(name).map_err(|_| Unsupported)?;
        if !branch[end..].starts_with(b" of ")
            || !unmatched.remove(name)
            || tips[name].as_bytes() != oid
        {
            return Err(Unsupported);
        }
    }
    if !unmatched.is_empty() {
        return Err(Unsupported);
    }
    Ok(())
}

#[test]
fn a_rewritten_source_name_is_not_a_rename_even_at_the_same_commit() {
    let oid = "a".repeat(40);
    let received = format!("{oid}\tnot-for-merge\tbranch 'cafe\u{301}' of peer\n");
    let tips = Tips::from([("café".to_owned(), oid)]);
    assert_eq!(verify_sources(received.as_bytes(), &tips), Err(Unsupported));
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
