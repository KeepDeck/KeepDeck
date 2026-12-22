//! Safe cleanup of confirmed leftovers under the root's startup lock. Only
//! our own exact root layout is considered: a privily owned `run-<id>` or
//! `.staging-<id>` directory, its existing owner-only `lock` file carrying
//! the complete marker for that id, and a successfully acquired non-blocking
//! lock on that file. Links are never followed. Below a confirmed run each
//! entry is confirmed by itself: what is not is left untouched, and keeps only
//! the directories that hold it, not the history beside it.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::ops::ControlFlow;
use std::os::unix::fs::{FileExt, MetadataExt};

use keepdeck_terminal::infrastructure::{is_block_file_name, is_session_dir_name};

use crate::fs_beneath::{self as fsb, Kind};

use super::{
    euid, validate_dir, validate_lock, INSTANCE_FORMAT, LOCK_FILE, RUN_PREFIX, STAGING_PREFIX,
};

/// The outcome of closing one already-owned run while its lock is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClosedRun {
    Closed,
    Retained,
}

/// Whether the root is ours alone, and its entries can be removed.
fn can_clean(root_dir: &File) -> bool {
    validate_dir(root_dir).is_ok()
        && root_dir
            .metadata()
            .is_ok_and(|meta| meta.mode() & 0o300 == 0o300)
}

pub(super) fn reap(root_dir: &File) {
    if !can_clean(root_dir) {
        return;
    }
    sweep(root_dir, |name| {
        if let Some(id) = id_after(name, RUN_PREFIX) {
            reap_run(root_dir, name, id)
        } else if let Some(id) = id_after(name, STAGING_PREFIX) {
            reap_staging(root_dir, name, id)
        } else {
            false
        }
    });
}

/// Gives each name in `dir` to `remove`, which tells whether it removed that
/// entry. A walk whose entries go may miss others, so it is made again, but
/// only after one that removed some: what stays never keeps it going.
fn sweep(dir: &File, mut remove: impl FnMut(&OsStr) -> bool) {
    loop {
        let mut removed = false;
        let walked = fsb::walk_names_in(dir, |name| {
            removed |= remove(name);
            Ok(ControlFlow::Continue(()))
        });
        if walked.is_err() || !removed {
            return;
        }
    }
}

fn id_after<'a>(name: &'a OsStr, prefix: &str) -> Option<&'a str> {
    let name = name.to_str()?;
    let id = name.strip_prefix(prefix)?;
    (id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()))
    .then_some(id)
}

fn entry_matches(parent: &File, name: &OsStr, file: &File) -> bool {
    let Ok(stat) = fsb::stat_at(parent, name) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    stat.dev == meta.dev() && stat.ino == meta.ino()
}

/// Finish one published run whose lock descriptor is already held by its
/// owner. The parent directory must have been opened and validated by the
/// caller; only this run's exact entry is inspected, with no root walk.
pub(super) fn close_held(
    root_dir: &File,
    name: &OsStr,
    id: &str,
    lock: &File,
) -> ClosedRun {
    if !can_clean(root_dir) {
        return ClosedRun::Retained;
    }
    let Some(run) = open_private_dir(root_dir, name) else {
        return match fsb::stat_at(root_dir, name) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => ClosedRun::Closed,
            _ => ClosedRun::Retained,
        };
    };
    if !lock_marker_matches(lock, id) || !entry_matches(&run, OsStr::new(LOCK_FILE), lock) {
        return ClosedRun::Retained;
    }
    if finish_verified_run(root_dir, name, &run, lock) {
        ClosedRun::Closed
    } else {
        ClosedRun::Retained
    }
}

fn open_private_dir(root_dir: &File, name: &OsStr) -> Option<File> {
    let stat = fsb::stat_at(root_dir, name).ok()?;
    if stat.kind != Kind::Dir {
        return None;
    }
    let dir = fsb::open_at(root_dir, name, libc::O_DIRECTORY).ok()?;
    validate_dir(&dir).ok()?;
    let meta = dir.metadata().ok()?;
    (meta.dev() == stat.dev && meta.ino() == stat.ino).then_some(dir)
}

fn lock_marker_matches(file: &File, id: &str) -> bool {
    if validate_lock(file).is_err() {
        return false;
    }
    let Ok(meta) = file.metadata() else {
        return false;
    };
    let mut expected = Vec::with_capacity(INSTANCE_FORMAT.len() + id.len() + 1);
    expected.extend_from_slice(INSTANCE_FORMAT);
    expected.extend_from_slice(id.as_bytes());
    expected.push(b'\n');
    if u64::try_from(expected.len()).ok() != Some(meta.len()) {
        return false;
    }
    let mut bytes = vec![0u8; expected.len()];
    if file.read_exact_at(&mut bytes, 0).is_err() {
        return false;
    }
    bytes == expected
}

fn open_locked_marker(dir: &File, id: &str) -> Option<File> {
    let flags = libc::O_RDWR | libc::O_NONBLOCK;
    let file = fsb::open_with(dir, OsStr::new(LOCK_FILE), flags, 0).ok()?;
    if !lock_marker_matches(&file, id) {
        return None;
    }
    file.try_lock().ok()?;
    Some(file)
}

fn only_lock(dir: &File) -> bool {
    matches!(
        fsb::names_in(dir, 2),
        Ok(Some(names)) if names.len() == 1 && names[0].as_os_str() == OsStr::new(LOCK_FILE)
    )
}

fn verify_block_file(session: &File, name: &OsStr) -> Option<File> {
    let stat = fsb::stat_at(session, name).ok()?;
    if stat.kind != Kind::File {
        return None;
    }
    let file = fsb::open_at(session, name, libc::O_NONBLOCK).ok()?;
    let meta = file.metadata().ok()?;
    (meta.file_type().is_file()
        && meta.uid() == euid()
        && meta.dev() == stat.dev
        && meta.ino() == stat.ino)
        .then_some(file)
}

/// Removes the confirmed blocks of `session`, and nothing else in it.
fn clear_session(session: &File) {
    sweep(session, |name| {
        if !is_block_file_name(name) {
            return false;
        }
        let Some(block) = verify_block_file(session, name) else {
            return false;
        };
        let removed = fsb::remove_at(session, name, false).is_ok();
        drop(block);
        removed
    });
}

/// Clears the confirmed sessions of `run`, each while the run's lock file is
/// still the one held, and removes those left empty: the system refuses to
/// remove a directory that holds anything.
fn clear_run(run: &File, lock: &File) {
    sweep(run, |name| {
        if !is_session_dir_name(name) || !entry_matches(run, OsStr::new(LOCK_FILE), lock) {
            return false;
        }
        let Some(session) = open_private_dir(run, name) else {
            return false;
        };
        clear_session(&session);
        entry_matches(run, name, &session) && fsb::remove_at(run, name, true).is_ok()
    });
}

/// Clears a run confirmed by its held lock, and removes it once nothing but
/// that lock is left in it. Whether it is gone: with anything else left, the
/// lock file stays too, for a later startup to confirm the run by.
fn finish_verified_run(root_dir: &File, name: &OsStr, run: &File, lock: &File) -> bool {
    clear_run(run, lock);
    if !only_lock(run)
        || !entry_matches(root_dir, name, run)
        || !entry_matches(run, OsStr::new(LOCK_FILE), lock)
    {
        return false;
    }
    if fsb::remove_at(run, OsStr::new(LOCK_FILE), false).is_err() {
        return false;
    }
    fsb::remove_at(root_dir, name, true).is_ok()
}

fn reap_run(root_dir: &File, name: &OsStr, id: &str) -> bool {
    let Some(dir) = open_private_dir(root_dir, name) else {
        return false;
    };
    let Some(lock) = open_locked_marker(&dir, id) else {
        return false;
    };
    let closed = finish_verified_run(root_dir, name, &dir, &lock);
    drop(lock);
    closed
}

fn reap_staging(root_dir: &File, name: &OsStr, id: &str) -> bool {
    let Some(dir) = open_private_dir(root_dir, name) else {
        return false;
    };
    if !only_lock(&dir) {
        return false;
    }
    let Some(lock) = open_locked_marker(&dir, id) else {
        return false;
    };
    if !only_lock(&dir)
        || !entry_matches(root_dir, name, &dir)
        || !entry_matches(&dir, OsStr::new(LOCK_FILE), &lock)
    {
        return false;
    }
    if fsb::remove_at(&dir, OsStr::new(LOCK_FILE), false).is_err() {
        return false;
    }
    let removed = fsb::remove_at(root_dir, name, true);
    drop(lock);
    removed.is_ok()
}
