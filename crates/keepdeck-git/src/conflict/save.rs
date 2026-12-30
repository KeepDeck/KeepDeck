//! Publish through the pinned parent directory. Exchange keeps the displaced
//! entry available for verification even if a writer raced the last check.
use super::{
    observe, Changed, Checkout, Error, Target, TooLarge, Unavailable, Unsupported, MAX_BYTES,
};
use crate::{index, status};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_at, stat_beneath, stat_of, Kind, Stat};
use rustix::fs::{openat, unlinkat, AtFlags, Mode, OFlags};
use std::ffi::OsStr;
use std::fs::{File, Permissions};
use std::io::{Read, Seek, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use Error::Uncertain;

fn same(a: Stat, b: Stat) -> bool {
    (a.dev, a.ino) == (b.dev, b.ino)
}

pub(crate) fn matches(file: &File, stamp: Stat, bytes: &[u8]) -> Result<(), Error> {
    let mut f = file;
    if stat_of(file)? != stamp {
        return Err(Changed);
    }
    f.rewind()?;
    let mut current = Vec::with_capacity(bytes.len());
    f.take(bytes.len() as u64 + 1).read_to_end(&mut current)?;
    if current != bytes || stat_of(file)? != stamp {
        return Err(Changed);
    }
    Ok(())
}

impl Target {
    fn path(&self) -> &Path {
        Path::new(OsStr::from_bytes(&self.path))
    }

    pub(super) fn verify_file(&self, checkout: &Checkout) -> Result<File, Error> {
        let root = open_dir(checkout.selected())?;
        let file = open_beneath(&root, self.path()).map_err(|_| Changed)?;
        matches(&file, self.stamp, self.working.as_bytes())?;
        if stat_beneath(&root, self.path()).map_err(|_| Changed)? != self.stamp {
            return Err(Changed);
        }
        Ok(file)
    }
}

// A new inode cannot silently drop custom permissions or metadata. Linux
// exposes POSIX ACLs as xattrs. macOS stores extended ACLs separately.
pub(crate) fn replaceable(file: &File) -> Result<u32, Error> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o7000 != 0 {
        return Err(Unsupported);
    }
    #[cfg(target_os = "linux")]
    if rustix::fs::flistxattr(file, &mut [0u8; 1][..]) != Ok(0) {
        return Err(Unsupported);
    }
    #[cfg(target_os = "macos")]
    {
        provenance(file)?;
        use std::{ffi::c_void, os::fd::AsRawFd};
        unsafe extern "C" {
            fn acl_get_fd_np(fd: i32, kind: i32) -> *mut c_void;
            fn acl_free(acl: *mut c_void) -> i32;
        }
        const ACL_TYPE_EXTENDED: i32 = 0x100;
        // SAFETY: the descriptor stays open. A returned ACL belongs to us
        // and must be released once. ENOENT on this fd means no ACL.
        let acl = unsafe { acl_get_fd_np(file.as_raw_fd(), ACL_TYPE_EXTENDED) };
        if !acl.is_null() {
            // SAFETY: non-null result of acl_get_fd_np above.
            unsafe { acl_free(acl) };
            return Err(Unsupported);
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::NotFound {
            return Err(Unsupported);
        }
    }
    Ok(meta.mode() & 0o777)
}

// macOS automatically stamps new files with provenance. Accept that one
// attribute only if the replacement carries the same value.
#[cfg(target_os = "macos")]
fn provenance(file: &File) -> Result<Option<Vec<u8>>, Error> {
    let mut names = [0; 128];
    let len = rustix::fs::flistxattr(file, &mut names[..]).map_err(|_| Unsupported)?;
    match &names[..len] {
        b"" => Ok(None),
        b"com.apple.provenance\0" => {
            let mut value = [0; 128];
            let n = rustix::fs::fgetxattr(file, "com.apple.provenance", &mut value[..])
                .map_err(|_| Unsupported)?;
            Ok(Some(value[..n].to_vec()))
        }
        _ => Err(Unsupported),
    }
}

pub(super) fn compatible(original: &File, new: &File) -> Result<(), Error> {
    let a = original.metadata()?;
    let b = new.metadata()?;
    if a.uid() != b.uid() || a.gid() != b.gid() {
        return Err(Unsupported);
    }
    replaceable(new)?;
    #[cfg(target_os = "macos")]
    if let Some(value) = provenance(original)? {
        if provenance(new)? != Some(value) {
            return Err(Unsupported);
        }
    }
    Ok(())
}

pub(super) fn scratch_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        ".keepdeck-merge-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

pub(crate) struct Pending<'a> {
    dir: &'a File,
    name: String,
    file: File,
}

impl<'a> Pending<'a> {
    pub(crate) fn write(dir: &'a File, mode: u32, bytes: &[u8]) -> Result<Self, Error> {
        let name = scratch_name();
        let file = openat(
            dir,
            name.as_str(),
            OFlags::CREATE | OFlags::EXCL | OFlags::RDWR | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        )
        .map_err(|e| {
            if e == rustix::io::Errno::EXIST {
                Error::Busy
            } else {
                Unavailable
            }
        })?;
        let mut pending = Self {
            dir,
            name,
            file: file.into(),
        };
        pending.file.write_all(bytes)?;
        pending.file.set_permissions(Permissions::from_mode(mode))?;
        pending.file.sync_all()?;
        Ok(pending)
    }

    fn at(&self) -> Result<Stat, Error> {
        stat_at(self.dir, OsStr::new(&self.name)).map_err(|_| Changed)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn exchange(&self, name: &OsStr) -> Result<(), Error> {
        use rustix::fs::{renameat_with, RenameFlags};
        renameat_with(
            self.dir,
            self.name.as_str(),
            self.dir,
            name,
            RenameFlags::EXCHANGE,
        )
        .map_err(|_| Unavailable)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn exchange(&self, _: &OsStr) -> Result<(), Error> {
        Err(Unsupported)
    }

    pub(crate) fn check(
        &self,
        original: Option<&File>,
        mode: u32,
        bytes: &[u8],
    ) -> Result<(), Error> {
        if let Some(original) = original {
            compatible(original, &self.file)?;
        }
        if replaceable(&self.file)? != mode {
            return Err(Changed);
        }
        matches(&self.file, self.at()?, bytes)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) fn create(&self, name: &OsStr, mode: u32, bytes: &[u8]) -> Result<(), Error> {
        use rustix::fs::{renameat_with, RenameFlags};
        self.check(None, mode, bytes)?;
        renameat_with(
            self.dir,
            self.name.as_str(),
            self.dir,
            name,
            RenameFlags::NOREPLACE,
        )
        .map_err(|_| Changed)?;
        let installed = stat_at(self.dir, name).map_err(|_| Uncertain)?;
        matches(&self.file, installed, bytes).map_err(|_| Uncertain)?;
        self.dir.sync_all().map_err(|_| Uncertain)
    }

    pub(crate) fn publish(
        &self,
        name: &OsStr,
        original: &File,
        (stamp, working): (Stat, &[u8]),
        result: &[u8],
        commit: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        let new = self.at()?;
        compatible(original, &self.file)?;
        matches(&self.file, new, result)?;
        matches(original, stamp, working)?;
        if stat_at(self.dir, name).map_err(|_| Changed)? != stamp || self.at()? != new {
            return Err(Changed);
        }
        self.exchange(name)?;
        self.finish(name, original, (stamp, working), (new, result), commit)
    }

    fn finish(
        &self,
        name: &OsStr,
        original: &File,
        (old, working): (Stat, &[u8]),
        (new, result): (Stat, &[u8]),
        commit: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        // A rename can change ctime even when no file content changed.
        let displaced = self.at().map_err(|_| Uncertain)?;
        let installed = stat_at(self.dir, name).map_err(|_| Uncertain)?;
        if !same(installed, new) || matches(&self.file, installed, result).is_err() {
            return Err(Uncertain);
        }
        let stale = displaced
            != (Stat {
                changed: displaced.changed,
                ..old
            })
            || matches(original, displaced, working).is_err()
            || replaceable(original).is_err();
        if self.at().ok() != Some(displaced) || stat_at(self.dir, name).ok() != Some(installed) {
            return Err(Uncertain);
        }
        let outcome = if stale { Err(Changed) } else { commit() };
        if self.at().ok() != Some(displaced) || stat_at(self.dir, name).ok() != Some(installed) {
            return Err(Uncertain);
        }
        if let Err(error) = outcome {
            if error == Uncertain {
                return Err(Uncertain);
            }
            // Restore a foreign entry only while both names are still ours
            // to exchange. Otherwise leave both versions for recovery.
            self.exchange(name).map_err(|_| Uncertain)?;
            return Err(error);
        }
        unlinkat(self.dir, self.name.as_str(), AtFlags::empty()).map_err(|_| Uncertain)?;
        self.dir.sync_all().map_err(|_| Uncertain)
    }
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let (Ok(at), Ok(held)) = (self.at(), stat_of(&self.file)) {
            if same(at, held) {
                let _ = unlinkat(self.dir, self.name.as_str(), AtFlags::empty());
            }
        }
    }
}

/// A fresh snapshot under index.lock validates the row, stages and checkout.
/// Do not stage the result. A new read is required after a successful save.
pub fn save(
    checkout: &Checkout,
    version: &str,
    index: usize,
    token: &str,
    result: &str,
) -> Result<(), Error> {
    if result.len() > MAX_BYTES {
        return Err(TooLarge);
    }
    if result.contains('\0') {
        return Err(Unsupported);
    }
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    checkout.verify().map_err(|_| Changed)?;
    let private = open_dir(&checkout.layout().private)?;
    let lock = index::FileLock::index(&private).map_err(|e| match e {
        index::Error::Busy => Error::Busy,
        _ => Unavailable,
    })?;
    let before = status::index_stamp(&private)?;
    let target = observe(checkout, version, index, &AtomicBool::new(false))?;
    if target.token != token {
        return Err(Changed);
    }
    let file = target.verify_file(checkout)?;
    let mode = replaceable(&file)?;
    let root = open_dir(checkout.selected())?;
    let path = target.path();
    let name = path.file_name().ok_or(Changed)?;
    let parent = match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(p) => open_beneath(&root, p).map_err(|_| Changed)?,
        None => root.try_clone()?,
    };
    if stat_of(&parent)?.kind != Kind::Dir
        || stat_at(&parent, name).map_err(|_| Changed)? != target.stamp
    {
        return Err(Changed);
    }
    let pending = Pending::write(&parent, mode, result.as_bytes())?;
    checkout.verify().map_err(|_| Changed)?;
    lock.owned().map_err(|_| Changed)?;
    if status::index_stamp(&private)? != before
        || stat_beneath(&root, path).map_err(|_| Changed)? != target.stamp
    {
        return Err(Changed);
    }
    pending.publish(
        name,
        &file,
        (target.stamp, target.working.as_bytes()),
        result.as_bytes(),
        || Ok(()),
    )
}

#[test]
fn index_refusal_rolls_back_a_binary_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = open_dir(tmp.path()).unwrap();
    let path = tmp.path().join("file");
    std::fs::write(&path, b"\0old").unwrap();
    let original = File::open(&path).unwrap();
    let pending = Pending::write(&dir, 0o644, b"\0new").unwrap();
    let result = pending.publish(
        OsStr::new("file"),
        &original,
        (stat_of(&original).unwrap(), b"\0old"),
        b"\0new",
        || {
            assert_eq!(std::fs::read(&path).unwrap(), b"\0new");
            Err(Changed)
        },
    );
    assert_eq!(result, Err(Changed));
    assert_eq!(std::fs::read(&path).unwrap(), b"\0old");
}

#[test]
fn an_editor_replacing_the_file_at_exchange_gets_its_version_back() {
    let tmp = tempfile::tempdir().unwrap();
    let root = open_dir(tmp.path()).unwrap();
    let path = tmp.path().join("file");
    let name = path.file_name().unwrap();
    std::fs::write(&path, "original").unwrap();
    let file = File::open(&path).unwrap();
    let old = stat_of(&file).unwrap();
    let pending = Pending::write(&root, 0o644, b"result").unwrap();
    let new = pending.at().unwrap();
    let editor = tmp.path().join("editor");
    std::fs::write(&editor, "external").unwrap();
    std::fs::rename(editor, &path).unwrap();
    pending.exchange(name).unwrap();
    assert_eq!(
        pending.finish(
            name,
            &file,
            (old, b"original"),
            (new, b"result"),
            || panic!("stale exchange")
        ),
        Err(Changed)
    );
    drop(pending);
    assert_eq!(std::fs::read(path).unwrap(), b"external");
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
}
