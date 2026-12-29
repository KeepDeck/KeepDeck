//! Discovery without a checkout. Pin the existing directory and stage the
//! entire operation in private storage. Never let clone delete a user's path.
use super::Directory;
use crate::{
    operation::remote::connection,
    trusted::{self, Scratch},
};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Changed,
    Occupied,
    InvalidUrl,
    Cancelled,
    Failed,
    Timeout,
    Unavailable,
    Partial,
}

impl From<trusted::Error> for Error {
    fn from(error: trusted::Error) -> Self {
        match error {
            trusted::Error::Cancelled => Self::Cancelled,
            trusted::Error::Timeout => Self::Timeout,
            trusted::Error::Unavailable => Self::Unavailable,
            _ => Self::Failed,
        }
    }
}

pub struct Destination {
    requested: PathBuf,
    held: Directory,
}

impl Destination {
    /// A failed rev-parse alone is never evidence. Reject worktrees, bare
    /// repositories, linked checkouts, broken markers and unreadable parents.
    pub fn inspect(path: &Path) -> Option<Self> {
        if !path.is_absolute() {
            return None;
        }
        let held = Directory::open(path).ok()?;
        let root = Self {
            requested: path.to_owned(),
            held,
        };
        root.check(false).ok()?;
        Some(root)
    }

    /// Directory identity for the host's write lock before a layout exists.
    pub fn path(&self) -> &Path {
        &self.held.path
    }

    fn check(&self, empty: bool) -> Result<(), Error> {
        if !self.held.current()
            || !self.requested.symlink_metadata().is_ok_and(|m| m.is_dir())
            || self.requested.canonicalize().ok().as_ref() != Some(&self.held.path)
        {
            return Err(Error::Changed);
        }
        for parent in self.held.path.ancestors() {
            if parent
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(std::ffi::OsStr::new(".git")))
            {
                return Err(Error::Changed);
            }
            for marker in [".git", "HEAD"] {
                match parent.join(marker).symlink_metadata() {
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Ok(_) => return Err(Error::Changed),
                    Err(_) => return Err(Error::Unavailable),
                }
            }
        }
        let mut entries = fs::read_dir(&self.held.path).map_err(|_| Error::Unavailable)?;
        if empty && entries.next().is_some() {
            return Err(Error::Occupied);
        }
        Ok(())
    }

    pub fn prepare(&self, address: Option<&str>, stop: &AtomicBool) -> Result<Prepared, Error> {
        self.check(address.is_some())?;
        let scratch = Scratch::empty()?;
        let command = match address {
            Some(url) => connection::public_clone(&scratch, url).ok_or(Error::InvalidUrl)?,
            None => scratch.git(),
        };
        let prepared = stage(scratch, command, address, stop)?;
        self.check(prepared.clone)?;
        Ok(prepared)
    }

    /// The caller holds the root lease. Cancellation wins until the final
    /// check. Once publication starts, never roll back by deleting names
    /// which may already have been replaced by another process.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn publish(&self, staged: Prepared, stop: &AtomicBool) -> Result<(), Error> {
        use rustix::fs::{renameat_with, RenameFlags};
        let incoming = staged.scratch.root().join("tree");
        let from = fs::File::open(&incoming).map_err(|_| Error::Unavailable)?;
        let mut names = Vec::new();
        if staged.clone {
            for entry in fs::read_dir(&incoming).map_err(|_| Error::Unavailable)? {
                let name = entry.map_err(|_| Error::Unavailable)?.file_name();
                if name != ".git" {
                    names.push(name);
                }
            }
        }
        names.push(".git".into());
        self.check(staged.clone)?;
        if stop.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        for (i, name) in names.iter().enumerate() {
            if let Err(error) = renameat_with(
                &from,
                name.as_os_str(),
                &self.held.file,
                name.as_os_str(),
                RenameFlags::NOREPLACE,
            ) {
                return Err(if i != 0 {
                    Error::Partial
                } else if error == rustix::io::Errno::EXIST {
                    Error::Occupied
                } else {
                    Error::Unavailable
                });
            }
        }
        if !self.held.current() || self.held.file.sync_all().is_err() {
            return Err(Error::Partial);
        }
        Ok(())
    }
}

pub struct Prepared {
    scratch: Scratch,
    clone: bool,
}

fn stage(
    scratch: Scratch,
    mut git: Command,
    address: Option<&str>,
    stop: &AtomicBool,
) -> Result<Prepared, Error> {
    git.env_remove("GIT_DIR");
    match address {
        Some(url) => {
            git.args([
                "clone",
                "--quiet",
                "--template=",
                "--no-local",
                "--no-recurse-submodules",
                "--",
                url,
                "tree",
            ]);
            trusted::limit_file(&mut git, 1024 * 1024 * 1024);
        }
        None => {
            git.args(["init", "--quiet", "--template=", "tree"]);
        }
    }
    trusted::run_until(
        git,
        Stdio::null(),
        4096,
        stop,
        Instant::now() + Duration::from_secs(300),
    )?;
    if !scratch
        .root()
        .join("tree/.git")
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir())
    {
        return Err(Error::Failed);
    }
    Ok(Prepared {
        scratch,
        clone: address.is_some(),
    })
}

#[cfg(test)]
mod tests;
