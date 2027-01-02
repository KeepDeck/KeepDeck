//! Discovery without a checkout. Pin the existing directory and stage the
//! entire operation in private storage. Never let clone delete a user's path.
use super::Directory;
use crate::{
    operation::remote::connection::{self, objects},
    trusted::{self, Scratch},
};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    io::ErrorKind,
    os::unix::ffi::OsStrExt,
    os::unix::fs::MetadataExt,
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
    Limit,
    EntryLimit,
    PathLimit,
    ListingLimit,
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
            trusted::Error::TooLarge => Self::Limit,
            trusted::Error::Timeout => Self::Timeout,
            trusted::Error::Unavailable => Self::Unavailable,
            _ => Self::Failed,
        }
    }
}

impl From<connection::Error> for Error {
    fn from(error: connection::Error) -> Self {
        match error {
            connection::Error::Cancelled => Self::Cancelled,
            connection::Error::Limit => Self::Limit,
            connection::Error::Timeout => Self::Timeout,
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

    pub fn verify(&self) -> Result<(), Error> {
        self.check(false)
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

    // Keep staging outside the assigned root until the writer has its
    // lease. NOREPLACE cannot move even one entry across devices.
    fn scratch(&self, temporary_device: Option<u64>) -> Result<Staging, Error> {
        let device = self.held.file.metadata().map_err(|_| Error::Unavailable)?.dev();
        let scratch = if temporary_device == Some(device) {
            Scratch::empty()?
        } else {
            let parent = self.path().parent().ok_or(Error::Unavailable)?;
            if parent.metadata().map_err(|_| Error::Unavailable)?.dev() != device {
                return Err(Error::Unavailable);
            }
            Scratch::empty_in(parent)?
        };
        Staging::pin(scratch, device)
    }

    pub fn prepare(&self, address: Option<&str>, stop: &AtomicBool) -> Result<Prepared, Error> {
        self.check(address.is_some())?;
        let staging = self.scratch(std::env::temp_dir().metadata().ok().map(|m| m.dev()))?;
        let command = match address {
            Some(url) => connection::public_clone(&staging.scratch, url).ok_or(Error::InvalidUrl)?,
            None => staging.scratch.git(),
        };
        let prepared = stage(staging, command, address, stop, objects::DISK_BYTES)?;
        self.check(prepared.clone)?;
        Ok(prepared)
    }

    /// The caller holds the root lease. Cancellation wins until the final
    /// check. Once publication starts, never roll back by deleting names
    /// which may already have been replaced by another process.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn publish(&self, staged: Prepared, stop: &AtomicBool) -> Result<(), Error> {
        self.install(staged, stop, || {})
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn install(
        &self,
        staged: Prepared,
        stop: &AtomicBool,
        mut moved: impl FnMut(),
    ) -> Result<(), Error> {
        use rustix::fs::{renameat_with, RenameFlags};
        if !staged.staging.held.current() {
            return Err(Error::Changed);
        }
        let from = keepdeck_fs::beneath::open_beneath(&staged.staging.held.file, Path::new("tree"))
            .map_err(|_| Error::Unavailable)?;
        let expected = if staged.clone {
            inventory(&from, Some(stop), staged.budget)?
        } else {
            BTreeMap::new()
        };
        let names = expected
            .keys()
            .map(PathBuf::as_path)
            .filter(|name| name.parent() == Some(Path::new("")) && *name != Path::new(".git"))
            .chain([Path::new(".git")]);
        self.check(staged.clone)?;
        if stop.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        for (i, name) in names.enumerate() {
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
            moved();
        }
        if self.held.file.sync_all().is_err()
            || (staged.clone
                && inventory(&self.held.file, None, staged.budget).as_ref() != Ok(&expected))
            || !self.held.current()
        {
            return Err(Error::Partial);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct InventoryBudget {
    entries: usize,
    paths: usize,
    bytes: u64,
}

// Compare the worktree itself, including ignored entries. Git status
// would skip them. Never follow a link or descend into Git's own data.
fn inventory(
    root: &fs::File,
    stop: Option<&AtomicBool>,
    mut budget: InventoryBudget,
) -> Result<BTreeMap<PathBuf, (u64, u64)>, Error> {
    use keepdeck_fs::beneath::{open_beneath, stat_at, Kind};
    let mut files = BTreeMap::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(path) = pending.pop() {
        let dir = if path.as_os_str().is_empty() {
            root.try_clone()
        } else {
            open_beneath(root, &path)
        }
        .map_err(|_| Error::Unavailable)?;
        for entry in rustix::fs::Dir::read_from(&dir).map_err(|_| Error::Unavailable)? {
            if stop.is_some_and(|s| s.load(Ordering::Acquire)) {
                return Err(Error::Cancelled);
            }
            let entry = entry.map_err(|_| Error::Unavailable)?;
            let name = entry.file_name().to_bytes();
            if matches!(name, b"." | b"..") {
                continue;
            }
            let name = OsStr::from_bytes(name);
            let stat = stat_at(&dir, name).map_err(|_| Error::Changed)?;
            let child = path.join(name);
            if files.len() == budget.entries {
                return Err(Error::EntryLimit);
            }
            budget.paths = budget.paths.checked_sub(child.as_os_str().len()).ok_or(Error::PathLimit)?;
            if stat.kind != Kind::Dir {
                budget.bytes = budget.bytes.checked_sub(stat.len).ok_or(Error::Limit)?;
            } else if child != Path::new(".git") {
                pending.push(child.clone());
            }
            files.insert(child, (stat.dev, stat.ino));
        }
    }
    Ok(files)
}

struct Staging {
    scratch: Scratch,
    held: Directory,
}

impl Staging {
    fn pin(mut scratch: Scratch, device: u64) -> Result<Self, Error> {
        // Even a failed open must not let TempDir recursively remove a
        // replacement by name. Until we have an empty, private directory
        // and a matching handle, there is nothing we can safely clean up.
        scratch.preserve();
        let held = Directory {
            path: scratch.root().to_owned(),
            file: keepdeck_fs::beneath::open_dir(scratch.root()).map_err(|_| Error::Unavailable)?,
        };
        let meta = held.file.metadata().map_err(|_| Error::Unavailable)?;
        if meta.dev() != device || meta.mode() & 0o077 != 0 {
            return Err(Error::Unavailable);
        }
        for entry in rustix::fs::Dir::read_from(&held.file).map_err(|_| Error::Unavailable)? {
            let entry = entry.map_err(|_| Error::Unavailable)?;
            if !matches!(entry.file_name().to_bytes(), b"." | b"..") {
                return Err(Error::Changed);
            }
        }
        if !held.current() {
            return Err(Error::Changed);
        }
        Ok(Self { scratch, held })
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.held.current() || clear_staging(&self.held.file).is_err() {
            return;
        }
        // The final operation by name can only remove an empty directory.
        if self.held.current() {
            let _ = fs::remove_dir(&self.held.path);
        }
    }
}

// Walk relative to the original descriptor even if a sibling replaces
// the temporary name after the identity check. Never follow cloned links.
fn clear_staging(root: &fs::File) -> std::io::Result<()> {
    use keepdeck_fs::beneath::{open_beneath, stat_at, stat_of, Kind};
    use rustix::fs::{unlinkat, AtFlags, Dir};
    let device = root.metadata()?.dev();
    let mut stack = Vec::new();
    let mut dir = root.try_clone()?;
    let mut entries = Dir::read_from(&dir)?;
    loop {
        let Some(entry) = entries.next() else {
            let Some((parent, rest, name)) = stack.pop() else {
                return Ok(());
            };
            dir = parent;
            entries = rest;
            unlinkat(&dir, name, AtFlags::REMOVEDIR)?;
            continue;
        };
        let entry = entry?;
        let name = entry.file_name().to_bytes();
        if matches!(name, b"." | b"..") {
            continue;
        }
        let name = OsStr::from_bytes(name);
        let stat = stat_at(&dir, name)?;
        if stat.kind == Kind::Dir {
            let child = open_beneath(&dir, Path::new(name))?;
            if stat.dev != device || stat_of(&child)? != stat {
                return Err(ErrorKind::InvalidData.into());
            }
            stack.push((dir, entries, name.to_owned()));
            dir = child;
            entries = Dir::read_from(&dir)?;
        } else {
            unlinkat(&dir, name, AtFlags::empty())?;
        }
    }
}

pub struct Prepared {
    staging: Staging,
    clone: bool,
    budget: InventoryBudget,
}

fn stage(
    staging: Staging,
    mut git: Command,
    address: Option<&str>,
    stop: &AtomicBool,
    limit: u64,
) -> Result<Prepared, Error> {
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut prepared = Prepared {
        staging,
        clone: address.is_some(),
        budget: InventoryBudget {
            entries: crate::status::MAX_ENTRIES,
            paths: crate::compare::MAX_BYTES,
            bytes: limit,
        },
    };
    if stop.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    git.env_remove("GIT_DIR");
    match address {
        Some(url) => {
            objects::space(prepared.staging.scratch.root())?;
            git.args([
                "-c",
                "fetch.unpackLimit=1",
                "-c",
                "fetch.fsckObjects=true",
                "-c",
                "pack.threads=1",
                "clone",
                "--quiet",
                "--no-checkout",
                "--template=",
                "--no-local",
                "--no-recurse-submodules",
                "--",
                url,
                "tree",
            ]);
            trusted::limit_file(&mut git, objects::FILE_BYTES);
        }
        None => {
            git.args(["init", "--quiet", "--template=", "tree"]);
        }
    }
    trusted::run_until(git, Stdio::null(), 4096, stop, deadline)?;
    if !prepared.staging.held.current() {
        return Err(Error::Changed);
    }
    if !prepared
        .staging
        .scratch
        .root()
        .join("tree/.git")
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir())
    {
        return Err(Error::Failed);
    }
    if prepared.clone {
        prepared.budget.bytes = materialize(&prepared.staging.scratch, limit, stop, deadline)?;
    }
    Ok(prepared)
}

fn materialize(
    scratch: &Scratch,
    limit: u64,
    stop: &AtomicBool,
    deadline: Instant,
) -> Result<u64, Error> {
    let tree = scratch.root().join("tree");
    let data = tree.join(".git");
    let budget = || {
        let stored = objects::disk(&data, stop, deadline)?;
        limit.checked_sub(stored).ok_or(Error::Limit)
    };
    let remaining = budget()?;
    // Only the clone above may use the network. The worktree is still
    // private and empty, including for a remote with an unborn HEAD.
    let local = |args: &[&str], cap| {
        let mut git = scratch.git();
        git.current_dir(&tree)
            .env("GIT_DIR", &data)
            .env("GIT_WORK_TREE", &tree)
            .args(args);
        trusted::limit_file(&mut git, objects::FILE_BYTES);
        trusted::run_until(git, Stdio::null(), cap, stop, deadline)
    };
    let head = local(&["rev-parse", "--revs-only", "HEAD"], 128)?;
    if head.is_empty() {
        return Ok(remaining);
    }
    let head = head.strip_suffix(b"\n").ok_or(Error::Failed)?;
    let oid = crate::operation::oid(head, head.len()).ok_or(Error::Failed)?;
    let rows = local(
        &["ls-tree", "-r", "-z", "--long", &oid, "--"],
        crate::compare::MAX_BYTES,
    )
    .map_err(|error| match error {
        trusted::Error::TooLarge => Error::ListingLimit,
        other => other.into(),
    })?;
    objects::check_materialization(&rows, remaining, true)?;
    objects::space(&tree)?;
    local(&["read-tree", "--reset", "-u", &oid], 4096)?;
    // Include the newly written index when checking actual checkout bytes.
    budget()
}

#[cfg(test)]
mod tests;
