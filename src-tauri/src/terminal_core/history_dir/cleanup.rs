//! Safe cleanup of confirmed leftovers under the root's startup lock. Only
//! our own exact root layout is considered: a privily owned `run-<id>` or
//! `.staging-<id>` directory, its existing owner-only `lock` file carrying
//! the complete marker for that id, and a successfully acquired non-blocking
//! lock on that file. Links are never followed and unconfirmed objects are
//! left untouched for a later retry.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;

use crate::fs_beneath::{self as fsb, Kind};

use super::{c_name, euid, INSTANCE_FORMAT, LOCK_FILE, RUN_PREFIX, STAGING_PREFIX};

const MAX_ROOT_ENTRIES: usize = 4096;
const MAX_DIR_ENTRIES: usize = 4096;

pub(super) fn reap(root_dir: &File) {
    let Ok(meta) = root_dir.metadata() else {
        return;
    };
    if meta.uid() != euid() || meta.mode() & 0o077 != 0 || meta.mode() & 0o300 != 0o300 {
        return;
    }
    let Ok(Some(names)) = fsb::names_in(root_dir, MAX_ROOT_ENTRIES) else {
        return;
    };
    for name in names {
        if let Some(id) = id_after(&name, RUN_PREFIX) {
            reap_run(root_dir, &name, id);
        } else if let Some(id) = id_after(&name, STAGING_PREFIX) {
            reap_staging(root_dir, &name, id);
        }
    }
}

fn id_after<'a>(name: &'a OsStr, prefix: &str) -> Option<&'a str> {
    let name = name.to_str()?;
    let id = name.strip_prefix(prefix)?;
    (id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()))
        .then_some(id)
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
    let mut file = unsafe { File::from_raw_fd(fd) };
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.uid() != euid() || meta.mode() & 0o077 != 0 {
        return None;
    }
    let mut expected = Vec::with_capacity(INSTANCE_FORMAT.len() + id.len() + 1);
    expected.extend_from_slice(INSTANCE_FORMAT);
    expected.extend_from_slice(id.as_bytes());
    expected.push(b'\n');
    if u64::try_from(expected.len()).ok()? != meta.len() {
        return None;
    }
    let mut bytes = vec![0u8; expected.len()];
    file.read_exact(&mut bytes).ok()?;
    if bytes != expected {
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

fn reap_staging(root_dir: &File, name: &OsStr, id: &str) {
    let Some(dir) = open_private_dir(root_dir, name) else {
        return;
    };
    if !only_lock(&dir) {
        return;
    }
    let Some(lock) = open_locked_marker(&dir, id) else {
        return;
    };
    if !only_lock(&dir) {
        return;
    }
    if fsb::remove_at(&dir, OsStr::new(LOCK_FILE), false).is_err() {
        return;
    }
    let removed = fsb::remove_at(root_dir, name, true);
    drop(lock);
    let _ = removed;
}

fn reap_run(root_dir: &File, name: &OsStr, id: &str) {
    let Some(dir) = open_private_dir(root_dir, name) else {
        return;
    };
    let Some(lock) = open_locked_marker(&dir, id) else {
        return;
    };
    if clear_contents(&dir, true).is_err() {
        return;
    }
    if !only_lock(&dir) {
        return;
    }
    if fsb::remove_at(&dir, OsStr::new(LOCK_FILE), false).is_err() {
        return;
    }
    let removed = fsb::remove_at(root_dir, name, true);
    drop(lock);
    let _ = removed;
}

fn clear_contents(dir: &File, keep_lock: bool) -> io::Result<()> {
    let Some(names) = fsb::names_in(dir, MAX_DIR_ENTRIES)? else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "history directory has too many entries",
        ));
    };
    for name in names {
        if keep_lock && name.as_os_str() == OsStr::new(LOCK_FILE) {
            continue;
        }
        remove_entry(dir, &name)?;
    }
    Ok(())
}

fn remove_entry(dir: &File, name: &OsStr) -> io::Result<()> {
    let stat = match fsb::stat_at(dir, name) {
        Ok(stat) => stat,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if stat.kind == Kind::Dir {
        let child = fsb::open_at(dir, name, libc::O_DIRECTORY)?;
        clear_contents(&child, false)?;
        fsb::remove_at(dir, name, true)
    } else {
        fsb::remove_at(dir, name, false)
    }
}
