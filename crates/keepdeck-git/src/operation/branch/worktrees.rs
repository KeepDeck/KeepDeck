//! Git reports attached branches directly. During a rebase or bisect
//! HEAD can be detached while the original branch is still held.
use super::{Error, Error::*};
use crate::checkout::Checkout;
use crate::operation::{exists, marker};
use crate::{guard, head, worktree};
use keepdeck_fs::beneath::{open_beneath, open_dir, Kind};
use std::ffi::OsStr;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

fn reserved(dir: &File, names: &[&str]) -> Result<bool, Error> {
    for name in ["rebase-merge", "rebase-apply"] {
        if exists(dir, name, Kind::Dir)? {
            let held = marker(dir, &format!("{name}/head-name"), 4096)?.ok_or(Busy)?;
            let held = held.strip_suffix(b"\n").unwrap_or(&held);
            if names.iter().any(|n| n.as_bytes() == held) {
                return Ok(true);
            }
            if exists(dir, &format!("{name}/update-refs"), Kind::File)? {
                return Err(Busy);
            }
        }
    }
    if let Some(start) = marker(dir, "BISECT_START", 4096)? {
        let start = start.strip_suffix(b"\n").unwrap_or(&start);
        if names.iter().any(|n| {
            n.as_bytes() == start || n.as_bytes().strip_prefix(b"refs/heads/") == Some(start)
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

// Stay under the common Git directory. Never follow a registered worktree
// path to inspect a different checkout.
fn reservations(checkout: &Checkout, main: &Path, names: &[&str]) -> Result<(), Error> {
    let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
    if reserved(&common, names)? {
        return Err(Occupied(main.to_owned()));
    }
    if !exists(&common, "worktrees", Kind::Dir)? {
        return Ok(());
    }
    let links = open_beneath(&common, Path::new("worktrees")).map_err(|_| Unavailable)?;
    for (i, entry) in rustix::fs::Dir::read_from(&links)
        .map_err(|_| Unavailable)?
        .enumerate()
    {
        if i >= 4096 {
            return Err(Unsupported);
        }
        let entry = entry.map_err(|_| Unavailable)?;
        let name = entry.file_name().to_bytes();
        if matches!(name, b"." | b"..") {
            continue;
        }
        let admin =
            open_beneath(&links, Path::new(OsStr::from_bytes(name))).map_err(|_| Unavailable)?;
        if reserved(&admin, names)? {
            let pointer = marker(&admin, "gitdir", 8192)?.ok_or(Busy)?;
            let path = Path::new(OsStr::from_bytes(
                pointer.strip_suffix(b"\n").unwrap_or(&pointer),
            ));
            if !path.is_absolute() || !path.ends_with(".git") {
                return Err(Busy);
            }
            return Err(Occupied(path.parent().ok_or(Busy)?.to_owned()));
        }
    }
    Ok(())
}

pub(super) fn check(checkout: &Checkout, names: &[&str]) -> Result<Vec<u8>, Error> {
    let root = checkout.selected();
    let result = guard::read(
        root,
        &["worktree", "list", "--porcelain", "-z"],
        worktree::ROOTS_LISTING_MAX_BYTES,
    )?;
    if result.truncated {
        return Err(Unsupported);
    }
    let mut fields = result
        .bytes
        .strip_suffix(&[0])
        .ok_or(Unavailable)?
        .split(|b| *b == 0);
    let mut main = None;
    let mut selected = false;
    while let Some(row) = fields.next() {
        let path = Path::new(OsStr::from_bytes(
            row.strip_prefix(b"worktree ").ok_or(Unavailable)?,
        ));
        if !path.is_absolute() {
            return Err(Unavailable);
        }
        main.get_or_insert(path);
        let mut branch = None;
        let (mut bare, mut detached, mut head, mut gone) = (false, false, false, false);
        loop {
            let field = fields.next().ok_or(Unavailable)?;
            match field {
                b"" => break,
                b"bare" if !bare => bare = true,
                b"detached" if !detached => detached = true,
                b"locked" => {}
                _ if field.starts_with(b"locked ") => {}
                _ if field == b"prunable" || field.starts_with(b"prunable ") => gone = true,
                _ if field.starts_with(b"HEAD ") && !head => {
                    let oid = std::str::from_utf8(&field[5..]).map_err(|_| Unavailable)?;
                    if !head::is_commit_sha(oid) {
                        return Err(Unavailable);
                    }
                    head = true;
                }
                _ if field.starts_with(b"branch refs/heads/") && branch.is_none() => {
                    branch = Some(&field[7..])
                }
                _ => return Err(Unavailable),
            }
        }
        if bare {
            if head || detached || branch.is_some() {
                return Err(Unavailable);
            }
            continue;
        }
        if !head || detached == branch.is_some() {
            return Err(Unavailable);
        }
        if path == root {
            if selected || gone {
                return Err(Changed);
            }
            selected = true;
        } else if branch.is_some_and(|b| names.iter().any(|n| n.as_bytes() == b)) {
            return Err(if gone {
                Busy
            } else {
                Occupied(path.to_owned())
            });
        }
    }
    if !selected {
        return Err(Changed);
    }
    if !names.is_empty() {
        reservations(checkout, main.ok_or(Unavailable)?, names)?;
    }
    Ok(result.bytes)
}
