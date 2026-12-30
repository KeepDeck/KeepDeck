use super::{Checkout, Error, Plan};
use crate::{head, operation::plan, reflog, refs};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_at, Kind};
use rustix::fs::{Dir, FileType};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// Removing the registration also drops its private HEAD and reflog.
/// Only a direct shared ref can keep that history independently.
pub(super) fn check_head(
    checkout: &Checkout,
    removal: &Plan,
    target: Option<&Checkout>,
) -> Result<(), Error> {
    if !head::is_commit_sha(&removal.head) {
        return Err(Error::Changed);
    }
    let root = checkout.selected();
    let refs = refs::read(root)?;
    if let Some(branch) = &removal.branch {
        plan::direct(&refs, &format!("refs/heads/{branch}"), &removal.head)?;
    }
    let mut ids = match target {
        Some(target) => reflog::private_commits(target).map_err(|error| match error {
            reflog::Error::Changed => Error::Changed,
            _ => Error::Unsupported,
        })?,
        None => Default::default(),
    };
    if removal.branch.is_some() {
        ids.remove(&removal.head);
        if ids.is_empty() {
            return Ok(());
        }
    } else {
        ids.insert(removal.head.clone());
    }
    plan::check_history(checkout)?;
    let tips = refs
        .iter()
        .filter(|r| r.symbolic.is_none())
        .filter(|r| r.name.starts_with(b"refs/heads/") || r.name.starts_with(b"refs/tags/"))
        .filter_map(|r| r.commit.as_deref());
    if !plan::all_reachable(root, ids.iter().map(String::as_str), tips)? {
        return Err(Error::Unsupported);
    }
    Ok(())
}

/// Git hides .git even in a directory whose files all belong to the outer
/// index. Inspect names relative to held directories without following links.
pub(super) fn check_nested(path: &Path) -> Result<(), Error> {
    let root = open_dir(path).map_err(|_| Error::Changed)?;
    let entries = Dir::read_from(&root).map_err(|_| Error::Unavailable)?;
    let mut stack = vec![(root, entries)];
    while let Some((dir, entries)) = stack.last_mut() {
        let Some(entry) = entries.next() else {
            stack.pop();
            continue;
        };
        let entry = entry.map_err(|_| Error::Unavailable)?;
        let name = entry.file_name().to_bytes();
        if matches!(name, b"." | b"..") {
            continue;
        }
        if name.eq_ignore_ascii_case(b".git") {
            if stack.len() == 1 && name == b".git" {
                continue;
            }
            return Err(Error::Dirty);
        }
        let name = OsStr::from_bytes(name);
        let is_dir = match entry.file_type() {
            FileType::Directory => true,
            FileType::Unknown => stat_at(dir, name).map_err(|_| Error::Changed)?.kind == Kind::Dir,
            _ => false,
        };
        if is_dir {
            let child = open_beneath(dir, Path::new(name)).map_err(|_| Error::Changed)?;
            let entries = Dir::read_from(&child).map_err(|_| Error::Unavailable)?;
            stack.push((child, entries));
        }
    }
    Ok(())
}
