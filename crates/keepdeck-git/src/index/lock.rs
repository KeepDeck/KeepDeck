//! Use Git's file and ref locks. Never unlink another writer's lock.
use super::{
    cmd, command, evidence::stable_digest, Base, Changed, Error, Frozen, TooLarge, Unavailable,
    INDEX_BYTES,
};
use crate::refs::transaction::{self, Transaction};
use keepdeck_fs::beneath::{stat_beneath, stat_of, Kind, Stat};
use rustix::fs::{openat, renameat, unlinkat, AtFlags, Mode, OFlags};
use std::fs::{File, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

pub(crate) struct FileLock {
    private: File,
    file: File,
    lock: &'static str,
    target: &'static str,
}

impl FileLock {
    pub(crate) fn head(private: &File) -> Result<Self, Error> {
        Self::acquire(private, "HEAD.lock", "HEAD", Mode::from_raw_mode(0o666))
    }

    pub fn index(private: &File) -> Result<Self, Error> {
        Self::acquire(private, "index.lock", "index", Mode::from_raw_mode(0o666))
    }

    // Both refs/stash and its log use the same basename in different directories.
    pub(super) fn stash(dir: &File) -> Result<Self, Error> {
        Self::acquire(dir, "stash.lock", "stash", Mode::from_raw_mode(0o600))
    }

    pub(crate) fn stage(&mut self, data: &[u8]) -> Result<Stat, Error> {
        self.file.write_all(data)?;
        self.file.sync_all()?;
        self.owned()
    }

    pub fn config(common: &File) -> Result<Self, Error> {
        Self::acquire(common, "config.lock", "config", Mode::from_raw_mode(0o600))
    }

    fn acquire(
        private: &File,
        lock: &'static str,
        target: &'static str,
        mode: Mode,
    ) -> Result<Self, Error> {
        // Keep creation, rename, cleanup and sync on the same directory.
        let private = private.try_clone()?;
        let file = openat(
            &private,
            lock,
            OFlags::CREATE | OFlags::EXCL | OFlags::RDWR | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            mode,
        )
        .map_err(|e| match e {
            rustix::io::Errno::EXIST => Error::Busy,
            _ => Unavailable,
        })?;
        Ok(Self {
            private,
            file: file.into(),
            lock,
            target,
        })
    }

    pub(crate) fn owned(&self) -> Result<Stat, Error> {
        let held = stat_of(&self.file)?;
        let at = stat_beneath(&self.private, Path::new(self.lock)).map_err(|_| Changed)?;
        if at.kind != Kind::File || (held.dev, held.ino) != (at.dev, at.ino) {
            return Err(Changed);
        }
        Ok(at)
    }

    pub fn write(&mut self, source: &Path, mode: Option<u32>) -> Result<(), Error> {
        let source = File::open(source)?;
        if let Some(mode) = mode {
            self.file.set_permissions(Permissions::from_mode(mode))?;
        }
        let max = INDEX_BYTES as u64;
        if io::copy(&mut source.take(max + 1), &mut self.file)? > max {
            return Err(TooLarge);
        }
        self.file.sync_all()?;
        Ok(())
    }

    pub fn digest(&mut self) -> Result<(Stat, [u8; 32]), Error> {
        let stamp = self.owned()?;
        Ok((stamp, stable_digest(&mut self.file, stamp)?))
    }

    pub fn verify(&mut self, stamp: Stat, digest: [u8; 32]) -> Result<(), Error> {
        if stable_digest(&mut self.file, stamp)? != digest {
            return Err(Changed);
        }
        Ok(())
    }

    pub fn publish(self, stamp: Stat) -> Result<(), Error> {
        self.publish_held(stamp)
    }

    // A failed ref rename must leave the caller holding the lock while
    // it checks whether the matching reflog can be rolled back.
    pub(super) fn publish_held(&self, stamp: Stat) -> Result<(), Error> {
        self.publish_with_sync(stamp, File::sync_all)
    }

    fn publish_with_sync(
        &self,
        stamp: Stat,
        sync_directory: impl FnOnce(&File) -> io::Result<()>,
    ) -> Result<(), Error> {
        if self.owned()? != stamp {
            return Err(Changed);
        }
        renameat(&self.private, self.lock, &self.private, self.target).map_err(|_| Unavailable)?;
        sync_directory(&self.private).map_err(|_| Error::Uncertain)
    }
}

#[test]
fn directory_sync_failure_after_rename_leaves_the_new_index_in_place() {
    use std::io::Write;
    let temp = tempfile::tempdir().unwrap();
    let dir = File::open(temp.path()).unwrap();
    let path = temp.path().join("index");
    std::fs::write(&path, "old").unwrap();
    let mut lock = FileLock::index(&dir).unwrap();
    lock.file.write_all(b"new").unwrap();
    let (stamp, _) = lock.digest().unwrap();
    let result = lock.publish_with_sync(stamp, |_| {
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        Err(io::Error::other("sync failed"))
    });
    assert_eq!(result, Err(Error::Uncertain));
    assert_eq!(std::fs::read(path).unwrap(), b"new");
    assert!(!temp.path().join("index.lock").exists());
}

impl Drop for FileLock {
    fn drop(&mut self) {
        if self.owned().is_ok() {
            let _ = unlinkat(&self.private, self.lock, AtFlags::empty());
        }
    }
}

pub(crate) struct Head {
    // Drop the child before releasing its private Git configuration.
    transaction: Transaction,
    pub(super) config: Arc<Frozen>,
}

impl Head {
    pub fn acquire(base: &Base) -> Result<Self, Error> {
        Self::prepare(base, None)
    }

    pub(crate) fn update(base: &Base, new: &str) -> Result<Self, Error> {
        Self::prepare(base, Some(new))
    }

    fn prepare(base: &Base, new: Option<&str>) -> Result<Self, Error> {
        // Even a verify-only transaction fires reference-transaction hooks.
        let config = Arc::new(if new.is_some() {
            Frozen::for_update(&base.layout)?
        } else {
            Frozen::for_index(&base.layout)?
        });
        let (mut git, _) = command(&base.layout.root, &["update-ref", "--stdin"]);
        config.configure(&mut git, &base.layout);
        // An omitted old value verifies nonexistence, including SHA-256
        // unborn branches. Git locks HEAD and its referent at prepare.
        let edit = match (new, &base.oid) {
            (None, Some(oid)) => format!("verify HEAD {oid}\n"),
            (None, None) => "verify HEAD\n".to_owned(),
            (Some(oid), Some(old)) => format!("update HEAD {oid} {old}\n"),
            (Some(oid), None) => format!("create HEAD {oid}\n"),
        };
        let transaction = match Transaction::prepare(git, edit, Instant::now() + cmd::GIT_TIMEOUT) {
            Ok(transaction) => transaction,
            Err(transaction::Error::Refused) => {
                if crate::repo::head_commit(&base.layout.root)? != base.oid {
                    return Err(Changed);
                }
                return Err(Error::Busy);
            }
            Err(_) => return Err(Unavailable),
        };
        let mut lock = Self {
            transaction,
            config,
        };
        lock.verify()?;
        Ok(lock)
    }

    pub(crate) fn commit(mut self) -> Result<(), Error> {
        self.verify()?;
        if !self.transaction.commit(Instant::now() + cmd::GIT_TIMEOUT) {
            return Err(Error::Uncertain);
        }
        Ok(())
    }

    pub fn verify(&mut self) -> Result<(), Error> {
        self.config.verify().map_err(|_| Changed)?;
        if !self.transaction.held()? {
            return Err(Changed);
        }
        Ok(())
    }
}
