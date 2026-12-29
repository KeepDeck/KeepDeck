//! Use the same two independent locks as other Git writers. Never move a
//! ref, and never unlink an index.lock left by somebody else.
use super::{
    cmd, guarded_command, Base, Changed, Error, Layout, TooLarge, Unavailable, INDEX_BYTES,
};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::Instant;

pub(super) struct Index {
    path: PathBuf,
    file: File,
}

impl Index {
    pub fn acquire(layout: &Layout) -> Result<Self, Error> {
        let path = layout.private.join("index.lock");
        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o666)
            .open(&path)
            .map_err(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    Error::Busy
                } else {
                    Unavailable
                }
            })?;
        Ok(Self { path, file })
    }

    fn owned(&self) -> bool {
        matches!((self.file.metadata(), fs::symlink_metadata(&self.path)),
            (Ok(held), Ok(at)) if at.is_file() && held.dev() == at.dev() && held.ino() == at.ino())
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

    pub fn publish(self) -> Result<(), Error> {
        if !self.owned() {
            return Err(Changed);
        }
        fs::rename(&self.path, self.path.with_file_name("index"))?;
        Ok(())
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        if self.owned() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(super) struct Head {
    child: keepdeck_proc::Helper,
    // Keep draining through the abort handshake, even after prepare.
    _stderr: cmd::StderrDrain,
}

impl Head {
    pub fn acquire(base: &Base) -> Result<Self, Error> {
        // Even a verify-only transaction fires reference-transaction hooks.
        let (git, _) = guarded_command(&base.layout.root, &["update-ref", "--stdin"])?;
        let (child, _stderr) = cmd::spawn(git, Stdio::piped())?;
        let mut lock = Self { child, _stderr };
        let mut stdout = lock.child.stdout.take().ok_or(Unavailable)?;
        let stdin = lock.child.stdin.as_mut().ok_or(Unavailable)?;
        // An omitted old value verifies nonexistence, including SHA-256
        // unborn branches. Git locks HEAD and its referent at prepare.
        writeln!(stdin, "start")?;
        match &base.oid {
            Some(oid) => writeln!(stdin, "verify HEAD {oid}")?,
            None => writeln!(stdin, "verify HEAD")?,
        }
        writeln!(stdin, "prepare")?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            const OK: &[u8] = b"start: ok\nprepare: ok\n";
            let mut answer = [0; OK.len()];
            let _ = tx.send(stdout.read_exact(&mut answer).is_ok() && answer == OK);
            let _ = io::copy(&mut stdout, &mut io::sink());
        });
        if !rx.recv_timeout(cmd::GIT_TIMEOUT).map_err(|_| Unavailable)? {
            if crate::repo::head_commit(&base.layout.root)? != base.oid {
                return Err(Changed);
            }
            return Err(Error::Busy);
        }
        Ok(lock)
    }

    pub fn verify(&mut self) -> Result<(), Error> {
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
