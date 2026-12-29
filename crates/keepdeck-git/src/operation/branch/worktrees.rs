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

pub(in crate::operation) struct Entry<'a> {
    pub path: &'a Path,
    pub head: Option<&'a str>,
    pub branch: Option<&'a [u8]>,
    pub locked: Option<&'a [u8]>,
    pub gone: bool,
}

pub(in crate::operation) fn listing(checkout: &Checkout) -> Result<Vec<u8>, Error> {
    let root = checkout.selected();
    let result = guard::read(
        root,
        &["worktree", "list", "--porcelain", "-z"],
        worktree::ROOTS_LISTING_MAX_BYTES,
    )?;
    if result.truncated {
        return Err(Unsupported);
    }
    Ok(result.bytes)
}

// Keep the bare first row: only the first entry owns the main checkout.
pub(in crate::operation) fn parse(bytes: &[u8]) -> Result<Vec<Entry<'_>>, Error> {
    let mut fields = bytes
        .strip_suffix(&[0])
        .ok_or(Unavailable)?
        .split(|b| *b == 0);
    let mut entries = Vec::new();
    while let Some(row) = fields.next() {
        let path = Path::new(OsStr::from_bytes(
            row.strip_prefix(b"worktree ").ok_or(Unavailable)?,
        ));
        if !path.is_absolute() {
            return Err(Unavailable);
        }
        let mut branch = None;
        let mut locked = None;
        let (mut bare, mut detached, mut head, mut gone) = (false, false, None, false);
        loop {
            let field = fields.next().ok_or(Unavailable)?;
            match field {
                b"" => break,
                b"bare" if !bare => bare = true,
                b"detached" if !detached => detached = true,
                b"locked" if locked.is_none() => locked = Some(&field[6..]),
                _ if field.starts_with(b"locked ") && locked.is_none() => {
                    locked = Some(&field[7..]);
                }
                _ if field == b"prunable" || field.starts_with(b"prunable ") => gone = true,
                _ if field.starts_with(b"HEAD ") && head.is_none() => {
                    let oid = std::str::from_utf8(&field[5..]).map_err(|_| Unavailable)?;
                    if !head::is_commit_sha(oid) {
                        return Err(Unavailable);
                    }
                    head = Some(oid);
                }
                _ if field.starts_with(b"branch refs/heads/") && branch.is_none() => {
                    branch = Some(&field[7..])
                }
                _ => return Err(Unavailable),
            }
        }
        if bare {
            if !entries.is_empty() || head.is_some() || detached || branch.is_some() {
                return Err(Unavailable);
            }
        } else if head.is_none() || detached == branch.is_some() {
            return Err(Unavailable);
        }
        entries.push(Entry {
            path,
            head,
            branch,
            locked,
            gone,
        });
    }
    Ok(entries)
}

pub(crate) fn check(checkout: &Checkout, names: &[&str]) -> Result<Vec<u8>, Error> {
    check_selection(checkout, names, None)
}

// submodule::child has verified the gitfile under the parent's modules/
// and rejected commondir. Git can print the private directory rather than
// core.worktree for this main entry. Never accept it for a branch plan.
pub(in crate::operation) fn check_gitlink(checkout: &Checkout) -> Result<Vec<u8>, Error> {
    let layout = checkout.layout();
    if layout.root != checkout.selected() || layout.common != layout.private {
        return Err(Changed);
    }
    let absorbed = layout.private != layout.root.join(".git");
    check_selection(checkout, &[], absorbed.then_some(layout.private.as_path()))
}

fn check_selection(
    checkout: &Checkout,
    names: &[&str],
    absorbed: Option<&Path>,
) -> Result<Vec<u8>, Error> {
    let bytes = listing(checkout)?;
    let entries = parse(&bytes)?;
    let mut selected = false;
    for (i, entry) in entries.iter().enumerate() {
        let Entry {
            path, branch, gone, ..
        } = *entry;
        if entry.head.is_none() {
            continue;
        }
        if path == checkout.selected() || (i == 0 && absorbed == Some(path)) {
            if selected || gone {
                return Err(Changed);
            }
            selected = true;
        } else if branch.is_some_and(|b| names.iter().any(|n| super::conflicts(b, n.as_bytes()))) {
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
        reservations(checkout, entries[0].path, names)?;
    }
    Ok(bytes)
}
