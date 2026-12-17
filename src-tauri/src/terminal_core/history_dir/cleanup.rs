//! Safe cleanup of confirmed leftovers under the root's startup lock. Only
//! our own exact root layout is considered: a privily owned `run-<id>` or
//! `.staging-<id>` directory, its existing owner-only `lock` file carrying
//! the complete marker for that id, and a successfully acquired non-blocking
//! lock on that file. Links are never followed and unconfirmed objects are
//! left untouched for a later retry.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::ops::ControlFlow;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileExt, MetadataExt};

use keepdeck_terminal::infrastructure::{is_block_file_name, is_session_dir_name};

use crate::fs_beneath::{self as fsb, Kind};

use super::{c_name, euid, INSTANCE_FORMAT, LOCK_FILE, RUN_PREFIX, STAGING_PREFIX};

/// The outcome of closing one already-owned run while its lock is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClosedRun {
    Closed,
    Retained,
}

pub(super) fn reap(root_dir: &File) {
    let Ok(meta) = root_dir.metadata() else {
        return;
    };
    if meta.uid() != euid() || meta.mode() & 0o077 != 0 || meta.mode() & 0o300 != 0o300 {
        return;
    }
    loop {
        let mut removed = false;
        let walked = fsb::walk_names_in(root_dir, |name| {
            if let Some(id) = id_after(name, RUN_PREFIX) {
                if reap_run(root_dir, name, id) {
                    removed = true;
                }
            } else if let Some(id) = id_after(name, STAGING_PREFIX) {
                if reap_staging(root_dir, name, id) {
                    removed = true;
                }
            }
            Ok(ControlFlow::Continue(()))
        });
        if walked.is_err() || !removed {
            break;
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
    let Ok(meta) = root_dir.metadata() else {
        return ClosedRun::Retained;
    };
    if meta.uid() != euid() || meta.mode() & 0o077 != 0 || meta.mode() & 0o300 != 0o300 {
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
    let meta = dir.metadata().ok()?;
    if !meta.file_type().is_dir()
        || meta.uid() != euid()
        || meta.mode() & 0o077 != 0
        || meta.dev() != stat.dev
        || meta.ino() != stat.ino
    {
        return None;
    }
    Some(dir)
}

fn lock_marker_matches(file: &File, id: &str) -> bool {
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.file_type().is_file() || meta.uid() != euid() || meta.mode() & 0o077 != 0 {
        return false;
    }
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
    let name = c_name(OsStr::new(LOCK_FILE)).ok()?;
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDWR | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            0 as libc::c_uint,
        )
    };
    if fd < 0 {
        return None;
    }
    // SAFETY: the descriptor was just opened by libc and is owned here.
    let file = unsafe { File::from_raw_fd(fd) };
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

fn verify_session_contents(session: &File) -> bool {
    let mut valid = true;
    let walked = fsb::walk_names_in(session, |name| {
        if !valid {
            return Ok(ControlFlow::Break(()));
        }
        if !is_block_file_name(name) || verify_block_file(session, name).is_none() {
            valid = false;
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(()))
    });
    matches!(walked, Ok(())) && valid
}

fn verify_run_contents(run: &File, lock: &File) -> bool {
    let mut valid = true;
    let mut lock_seen = false;
    let walked = fsb::walk_names_in(run, |name| {
        if !valid {
            return Ok(ControlFlow::Break(()));
        }
        if name == OsStr::new(LOCK_FILE) {
            if !entry_matches(run, name, lock) {
                valid = false;
                return Ok(ControlFlow::Break(()));
            }
            lock_seen = true;
            return Ok(ControlFlow::Continue(()));
        }
        if !is_session_dir_name(name) {
            valid = false;
            return Ok(ControlFlow::Break(()));
        }
        let Some(session) = open_private_dir(run, name) else {
            valid = false;
            return Ok(ControlFlow::Break(()));
        };
        if !verify_session_contents(&session) {
            valid = false;
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(()))
    });
    matches!(walked, Ok(())) && valid && lock_seen
}

fn clear_session(session: &File) -> bool {
    loop {
        let mut removed = false;
        let mut valid = true;
        let walked = fsb::walk_names_in(session, |name| {
            if !valid {
                return Ok(ControlFlow::Break(()));
            }
            if !is_block_file_name(name) {
                valid = false;
                return Ok(ControlFlow::Break(()));
            }
            let Some(block) = verify_block_file(session, name) else {
                valid = false;
                return Ok(ControlFlow::Break(()));
            };
            if fsb::remove_at(session, name, false).is_err() {
                valid = false;
                return Ok(ControlFlow::Break(()));
            }
            drop(block);
            removed = true;
            Ok(ControlFlow::Continue(()))
        });
        if !valid || walked.is_err() {
            return false;
        }
        if !removed {
            return true;
        }
    }
}

fn clear_run(root_dir: &File, name: &OsStr, run: &File, lock: &File) -> bool {
    loop {
        if !entry_matches(run, OsStr::new(LOCK_FILE), lock) {
            return false;
        }
        let mut removed = false;
        let mut valid = true;
        let walked = fsb::walk_names_in(run, |entry| {
            if !valid {
                return Ok(ControlFlow::Break(()));
            }
            if entry == OsStr::new(LOCK_FILE) {
                if !entry_matches(run, entry, lock) {
                    valid = false;
                    return Ok(ControlFlow::Break(()));
                }
                return Ok(ControlFlow::Continue(()));
            }
            if !is_session_dir_name(entry) {
                valid = false;
                return Ok(ControlFlow::Break(()));
            }
            let Some(session) = open_private_dir(run, entry) else {
                valid = false;
                return Ok(ControlFlow::Break(()));
            };
            if !verify_session_contents(&session)
                || !clear_session(&session)
                || !entry_matches(run, entry, &session)
                || fsb::remove_at(run, entry, true).is_err()
            {
                valid = false;
                return Ok(ControlFlow::Break(()));
            }
            removed = true;
            Ok(ControlFlow::Continue(()))
        });
        if !valid || walked.is_err() {
            return false;
        }
        if !removed {
            break;
        }
    }
    entry_matches(root_dir, name, run)
}

fn finish_verified_run(root_dir: &File, name: &OsStr, run: &File, lock: &File) -> bool {
    if !verify_run_contents(run, lock) {
        return false;
    }
    if !clear_run(root_dir, name, run, lock) {
        return false;
    }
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
