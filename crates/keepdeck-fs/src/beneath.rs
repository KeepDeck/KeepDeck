//! Read paths relative to an open directory, refusing symlink traversal.

use std::ffi::{CString, OsStr};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

/// What one name in a directory is, read without following it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    Link,
    /// A FIFO, a socket, a device: nothing a copy makes.
    Other,
}

/// One entry's identity and shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub kind: Kind,
    pub dev: u64,
    pub ino: u64,
    pub len: u64,
    pub runnable: bool,
    pub modified: (i64, i64),
    pub changed: (i64, i64),
}

/// Open the directory at `path` itself, refusing a link in its place.
pub fn open_dir(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

/// Open the entry at `rel` inside the directory `dir` one name at a time,
/// following no link at any step: a directory replaced by a link refuses the
/// open instead of leading out of the tree. Non-blocking, so a FIFO answers at
/// once (and is then refused as no file) rather than waiting for a writer.
pub fn open_beneath(dir: &File, rel: &Path) -> io::Result<File> {
    with_parent(dir, rel, |at, name| open_at(at, name, libc::O_NONBLOCK))
}

/// Inspect the leaf itself, including a symlink, without opening it.
/// Intermediate symlinks are refused just as for open_beneath.
pub fn stat_beneath(dir: &File, rel: &Path) -> io::Result<Stat> {
    with_parent(dir, rel, stat_at)
}

fn with_parent<T>(
    dir: &File,
    rel: &Path,
    visit: impl FnOnce(&File, &OsStr) -> io::Result<T>,
) -> io::Result<T> {
    let mut parts = rel.components().peekable();
    let mut at = None;
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        let parent = at.as_ref().unwrap_or(dir);
        if parts.peek().is_none() {
            return visit(parent, name);
        }
        at = Some(open_at(parent, name, libc::O_DIRECTORY)?);
    }
    Err(invalid())
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "expected a relative entry name",
    )
}

fn c_name(name: &OsStr) -> io::Result<CString> {
    if name.is_empty() || name == "." || name == ".." || name.as_bytes().contains(&b'/') {
        return Err(invalid());
    }
    CString::new(name.as_bytes()).map_err(|_| invalid())
}

/// Open `name` inside `dir` read-only, never following it.
pub fn open_at(dir: &File, name: &OsStr, flags: libc::c_int) -> io::Result<File> {
    open_with(dir, name, libc::O_RDONLY | flags, 0)
}

/// Open `name` inside `dir` as `flags` say, never following it; a file it
/// makes gets `mode`.
pub fn open_with(dir: &File, name: &OsStr, flags: libc::c_int, mode: u32) -> io::Result<File> {
    let name = c_name(name)?;
    let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: a NUL-terminated name and an open directory, both alive for the
    // call; the mode is passed as the variadic argument O_CREAT reads.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags, mode as libc::c_uint) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a descriptor this call just opened, owned by nothing else.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// What `name` inside `dir` is, the name itself and not what it points to.
pub fn stat_at(dir: &File, name: &OsStr) -> io::Result<Stat> {
    let name = c_name(name)?;
    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: a NUL-terminated name, an open directory and a buffer the size
    // of a stat, all alive for the call.
    if unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            name.as_ptr(),
            st.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fstatat succeeded, so it filled the buffer.
    let st = unsafe { st.assume_init() };
    let kind = match st.st_mode & libc::S_IFMT {
        libc::S_IFDIR => Kind::Dir,
        libc::S_IFREG => Kind::File,
        libc::S_IFLNK => Kind::Link,
        _ => Kind::Other,
    };
    // Widened to what `stat_of` reads through std: `dev_t` is an i32 on
    // macOS and a u64 on Linux, so its cast names no type; `off_t` is an i64,
    // and `ino_t` a u64 already.
    Ok(Stat {
        kind,
        modified: (st.st_mtime as _, st.st_mtime_nsec as _),
        changed: (st.st_ctime as _, st.st_ctime_nsec as _),
        dev: st.st_dev as _,
        ino: st.st_ino,
        len: st.st_size as u64,
        runnable: st.st_mode & (libc::S_IXUSR | libc::S_IXGRP | libc::S_IXOTH) != 0,
    })
}

/// What an open entry is.
pub fn stat_of(file: &File) -> io::Result<Stat> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let meta = file.metadata()?;
    let kind = if meta.is_dir() {
        Kind::Dir
    } else if meta.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    Ok(Stat {
        kind,
        modified: (meta.mtime(), meta.mtime_nsec()),
        changed: (meta.ctime(), meta.ctime_nsec()),
        dev: meta.dev(),
        ino: meta.ino(),
        len: meta.len(),
        runnable: meta.permissions().mode() & 0o111 != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn inspect_a_link_itself_without_observing_the_tree_it_points_to() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("inside");
        fs::create_dir(&base).unwrap();
        fs::write(tmp.path().join("outside"), "private").unwrap();
        symlink("..", base.join("link")).unwrap();
        let dir = open_dir(&base).unwrap();
        assert_eq!(
            stat_beneath(&dir, Path::new("link")).unwrap().kind,
            Kind::Link
        );
        for path in ["link/outside", "../outside", "/outside", ""] {
            assert!(stat_beneath(&dir, Path::new(path)).is_err());
            assert!(open_beneath(&dir, Path::new(path)).is_err());
        }
        assert!(stat_at(&dir, OsStr::new("link/outside")).is_err());
        assert!(open_at(&dir, OsStr::new(".."), 0).is_err());
    }

    #[test]
    fn replacement_of_a_file_with_the_same_length_changes_its_stamp() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = open_dir(tmp.path()).unwrap();
        let rel = Path::new("src/file");
        fs::create_dir(tmp.path().join("src")).unwrap();
        fs::write(tmp.path().join(rel), "one").unwrap();
        let old = open_beneath(&dir, rel).unwrap();
        let before = stat_beneath(&dir, rel).unwrap();
        assert_eq!(before, stat_of(&old).unwrap());
        fs::write(tmp.path().join("new"), "two").unwrap();
        fs::rename(tmp.path().join("new"), tmp.path().join(rel)).unwrap();
        assert_ne!(before, stat_beneath(&dir, rel).unwrap());
    }
}
