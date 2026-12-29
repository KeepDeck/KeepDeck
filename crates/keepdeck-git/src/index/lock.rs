//! Use Git's file and ref locks. Never unlink another writer's lock.
use super::{
    cmd, command, evidence::stable_digest, Base, Changed, Error, Frozen, TooLarge, Unavailable,
    INDEX_BYTES,
};
use keepdeck_fs::beneath::{stat_beneath, stat_of, Kind, Stat};
use rustix::fs::{openat, renameat, unlinkat, AtFlags, Mode, OFlags};
use std::fs::{File, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Instant;

pub(crate) struct FileLock {
    private: File,
    file: File,
    lock: &'static str,
    target: &'static str,
}

impl FileLock {
    pub fn index(private: &File) -> Result<Self, Error> {
        Self::acquire(private, "index.lock", "index", Mode::from_raw_mode(0o666))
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
        self.publish_with_sync(stamp, File::sync_all)
    }

    fn publish_with_sync(
        self,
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
    pub(super) config: Arc<Frozen>,
    child: keepdeck_proc::Helper,
    replies: mpsc::Receiver<bool>,
    // Keep draining through the abort handshake, even after prepare.
    _stderr: cmd::StderrDrain,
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
        let (child, _stderr) = cmd::spawn(git, Stdio::piped())?;
        let (tx, replies) = mpsc::channel();
        let mut lock = Self {
            config,
            child,
            replies,
            _stderr,
        };
        let mut stdout = lock.child.stdout.take().ok_or(Unavailable)?;
        let stdin = lock.child.stdin.as_mut().ok_or(Unavailable)?;
        // An omitted old value verifies nonexistence, including SHA-256
        // unborn branches. Git locks HEAD and its referent at prepare.
        writeln!(stdin, "start")?;
        match (new, &base.oid) {
            (None, Some(oid)) => writeln!(stdin, "verify HEAD {oid}")?,
            (None, None) => writeln!(stdin, "verify HEAD")?,
            (Some(oid), Some(old)) => writeln!(stdin, "update HEAD {oid} {old}")?,
            (Some(oid), None) => writeln!(stdin, "create HEAD {oid}")?,
        }
        writeln!(stdin, "prepare")?;
        let updating = new.is_some();
        std::thread::spawn(move || {
            const OK: &[u8] = b"start: ok\nprepare: ok\n";
            let mut answer = [0; OK.len()];
            let prepared = stdout.read_exact(&mut answer).is_ok() && answer == OK;
            let _ = tx.send(prepared);
            if prepared && updating {
                const COMMITTED: &[u8] = b"commit: ok\n";
                let mut reply = [0; COMMITTED.len()];
                let _ = tx.send(stdout.read_exact(&mut reply).is_ok() && reply == COMMITTED);
            }
            let _ = io::copy(&mut stdout, &mut io::sink());
        });
        if !lock
            .replies
            .recv_timeout(cmd::GIT_TIMEOUT)
            .map_err(|_| Unavailable)?
        {
            if crate::repo::head_commit(&base.layout.root)? != base.oid {
                return Err(Changed);
            }
            return Err(Error::Busy);
        }
        lock.verify()?;
        Ok(lock)
    }

    pub(crate) fn commit(mut self) -> Result<(), Error> {
        self.verify()?;
        // After sending commit, loss of a reply is not proof of failure.
        let mut input = self.child.stdin.take().ok_or(Unavailable)?;
        input.write_all(b"commit\n").map_err(|_| Error::Uncertain)?;
        drop(input);
        if self.replies.recv_timeout(cmd::GIT_TIMEOUT) != Ok(true)
            || !self
                .child
                .wait_until(Instant::now() + cmd::GIT_TIMEOUT)
                .is_some_and(|status| status.success())
        {
            return Err(Error::Uncertain);
        }
        Ok(())
    }

    pub fn verify(&mut self) -> Result<(), Error> {
        self.config.verify().map_err(|_| Changed)?;
        if self.child.try_wait()?.is_some() {
            return Err(Changed);
        }
        Ok(())
    }
}

impl Drop for Head {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = writeln!(stdin, "abort");
        }
        if self
            .child
            .wait_until(Instant::now() + cmd::GIT_TIMEOUT)
            .is_none()
        {
            self.child.kill_tree();
            let _ = self.child.wait();
        }
    }
}
