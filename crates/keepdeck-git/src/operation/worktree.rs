//! Fixed local primitives for the lifecycle worktree door. A registration
//! identifies a checkout, never permission to browse an arbitrary directory.
mod apply;
mod remove;

use super::branch::{self, worktrees};
use super::{control, exists, fingerprint, marker, Operation};
use crate::{checkout::Checkout, cmd, guard, head, refs, repo, status, worktree_base, GitError};
pub use apply::{reconcile, run, ResultState};
use keepdeck_fs::beneath::{open_dir, Kind};
pub use remove::check_nested;
use std::fs::{File, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum Action {
    Create {
        path: PathBuf,
        branch: String,
        commit: String,
        new_branch: bool,
    },
    Detach {
        path: PathBuf,
        commit: String,
    },
    Move {
        id: String,
        path: PathBuf,
    },
    Lock {
        id: String,
    },
    Unlock {
        id: String,
    },
    Remove {
        id: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    pub id: String,
    source: Option<Stamp>,
    admin: Option<Stamp>,
    pub path: PathBuf,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub main: bool,
    pub bare: bool,
    pub locked: bool,
    pub prunable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Main,
    Busy,
    Dirty,
    Locked,
    InvalidDestination,
    InvalidName,
    Exists,
    Occupied,
    Changed,
    Unsupported,
    ExternalFilter,
    Unavailable,
}

use Error::*;

impl From<GitError> for Error {
    fn from(error: GitError) -> Self {
        match error {
            GitError::ExternalFilter => ExternalFilter,
            _ => Unavailable,
        }
    }
}
impl From<branch::Error> for Error {
    fn from(value: branch::Error) -> Self {
        match value {
            branch::Error::Occupied(_) => Occupied,
            branch::Error::InvalidName => InvalidName,
            branch::Error::Busy => Busy,
            branch::Error::Changed => Changed,
            branch::Error::Unavailable => Unavailable,
            _ => Unsupported,
        }
    }
}
impl From<control::Error> for Error {
    fn from(value: control::Error) -> Self {
        match value {
            control::Error::Dirty => Dirty,
            control::Error::Busy | control::Error::Unresolved => Busy,
            control::Error::Changed => Changed,
            control::Error::Unavailable => Unavailable,
            control::Error::Unsupported => Unsupported,
            control::Error::ExternalFilter => ExternalFilter,
        }
    }
}

type Identity = (u64, u64);

/// A directory's device and inode, and its birth where the volume keeps one.
pub type Stamp = (Identity, Option<std::time::SystemTime>);

fn stamp(meta: &Metadata) -> Stamp {
    ((meta.dev(), meta.ino()), meta.created().ok())
}

fn directory(path: &Path) -> Result<File, Error> {
    let dir = open_dir(path).map_err(|_| Changed)?;
    if path.canonicalize().map_err(|_| Changed)? != path {
        return Err(Changed);
    }
    Ok(dir)
}

fn directory_stamp(path: &Path) -> Result<Stamp, Error> {
    Ok(stamp(&directory(path)?.metadata().map_err(|_| Changed)?))
}

fn identity(path: &Path) -> Result<Identity, Error> {
    Ok(directory_stamp(path)?.0)
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Plan {
    pub version: String,
    pub action: Action,
    pub repo: PathBuf,
    pub path: PathBuf,
    pub branch: Option<String>,
    pub head: String,
    pub common: Identity,
    pub source: Option<Identity>,
    pub admin: Option<Identity>,
    pub parent: Option<Identity>,
    pub root: Identity,
    pub registration: u64,
}

impl Plan {
    pub fn evidence(&self) -> String {
        format!("{:016x}", fingerprint(self))
    }
}

pub(super) fn read(checkout: &Checkout) -> Result<(Vec<Row>, u64), Error> {
    if checkout.layout().root != checkout.selected() {
        return Err(Unsupported);
    }
    read_listing(checkout)
}

fn read_listing(checkout: &Checkout) -> Result<(Vec<Row>, u64), Error> {
    let (rows, selected, key) = observe(checkout)?;
    selected.then_some((rows, key)).ok_or(Changed)
}

/// The rows, and whether the checkout asked from is one of them.
fn observe(checkout: &Checkout) -> Result<(Vec<Row>, bool, u64), Error> {
    checkout.verify().map_err(|_| Changed)?;
    let bytes = worktrees::listing(checkout)?;
    let entries = worktrees::parse(&bytes)?;
    let mut paths = std::collections::HashSet::new();
    let mut rows = Vec::new();
    let mut selected = false;
    for (index, entry) in entries.into_iter().enumerate() {
        if !paths.insert(entry.path) {
            return Err(Unsupported);
        }
        if entry.path == checkout.layout().root && entry.head.is_some() && !entry.gone {
            selected = true;
        }
        let branch = entry
            .branch
            .map(|name| {
                let name = name.strip_prefix(b"refs/heads/").ok_or(Unsupported)?;
                String::from_utf8(name.to_vec()).map_err(|_| Unsupported)
            })
            .transpose()?;
        // Git can reuse every field of a registration after remove + add.
        // Keep unavailable rows visible, but never act on an unpinned one.
        let source = entry
            .path
            .symlink_metadata()
            .ok()
            .filter(|m| m.is_dir())
            .map(|m| stamp(&m));
        // A new registration may reuse the root itself. A busy marker
        // does not change the registration or invalidate a listing.
        let admin = if index == 0 || entry.gone || source.is_none() {
            None
        } else {
            registration(&checkout.layout().common, entry.path)
                .ok()
                .map(|(_, admin, _)| admin)
        };
        let key = fingerprint((
            &checkout.layout().common,
            entry.path,
            source,
            admin,
            entry.head,
            &branch,
            entry.locked,
            entry.gone,
            index == 0,
        ));
        rows.push(Row {
            id: format!("{key:016x}"),
            source,
            admin,
            path: entry.path.to_owned(),
            head: entry.head.map(str::to_owned),
            branch,
            main: index == 0,
            bare: entry.head.is_none(),
            locked: entry.locked.is_some(),
            prunable: entry.gone,
        });
    }
    checkout.verify().map_err(|_| Changed)?;
    Ok((rows, selected, fingerprint(bytes)))
}

pub fn list(checkout: &Checkout) -> Result<Vec<Row>, Error> {
    Ok(read(checkout)?.0)
}

/// A row to show, with what names its registration.
pub struct Listed {
    pub row: Row,
    /// None for the main entry, and for a link that could not be proved.
    pub linked: Option<LinkedStamps>,
}

/// Every row, from any folder of a checkout. Only the markers are read for
/// each, as for [`Row::linked_id`]. Git names a branch before its directories
/// are stamped, so a row is one registration only if a second reading finds
/// it unchanged.
pub fn listed(checkout: &Checkout) -> Result<Vec<Listed>, Error> {
    let (rows, _, _) = observe(checkout)?;
    let again = read_listing(checkout).map_or_else(|_| Vec::new(), |(rows, _)| rows);
    Ok(rows
        .into_iter()
        .map(|row| Listed {
            linked: row.stamps().filter(|_| again.contains(&row)),
            row,
        })
        .collect())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Registration {
    /// Canonical checkout root, or the common directory for a bare main entry.
    pub path: PathBuf,
    /// The checkout's private Git directory.
    pub private: PathBuf,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub main: bool,
    pub bare: bool,
    /// Read with the branch and HEAD above. None for the main entry.
    pub linked: Option<LinkedStamps>,
}

/// What tells a linked registration from a later one at the same path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkedStamps {
    pub checkout: Stamp,
    pub admin: Stamp,
}

pub(crate) fn verified_registrations(checkout: &Checkout) -> Result<Vec<Registration>, Error> {
    let rows = read_listing(checkout)?.0;
    let registrations = rows
        .iter()
        .map(|row| {
            let private = row.verify(checkout, Verification::Registration)?;
            // Git reports a zero object ID for an unborn branch.
            let head = row
                .head
                .as_ref()
                .filter(|oid| oid.bytes().any(|b| b != b'0'));
            if !row.bare && head.is_none() && row.branch.is_none() {
                return Err(Changed);
            }
            Ok(Registration {
                path: row.path.clone(),
                private,
                branch: row.branch.clone(),
                head: head.cloned(),
                main: row.main,
                bare: row.bare,
                linked: row.stamps(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    // Git can silently omit an administrative directory with a missing gitdir.
    // Each linked row was verified above, so any extra directory is unaccounted for.
    if read_listing(checkout)?.0 != rows || worktrees::admin_count(checkout)? != rows.len() {
        return Err(Changed);
    }
    Ok(registrations)
}

enum Verification {
    Open,
    Registration,
}

/// One linked registration, whatever it has checked out. Git can hand the
/// same private directory to a copy of the checkout, and routing from the
/// old path still works then. Only the link back tells them apart.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Linked {
    common: PathBuf,
    path: PathBuf,
    source: Stamp,
    admin: Stamp,
}

impl Linked {
    pub fn read(common: &Path, path: &Path) -> Result<Self, Error> {
        let (source, admin, _) = registration(common, path)?;
        Ok(Self { common: common.to_owned(), path: path.to_owned(), source, admin })
    }

    pub fn stamps(&self) -> LinkedStamps {
        LinkedStamps { checkout: self.source, admin: self.admin }
    }

    pub fn id(&self) -> String {
        format!("{:016x}", fingerprint(self))
    }

    pub fn verify(&self) -> Result<(), Error> {
        (Self::read(&self.common, &self.path)? == *self).then_some(()).ok_or(Changed)
    }
}

impl Row {
    fn stamps(&self) -> Option<LinkedStamps> {
        let (checkout, admin) = self.source.zip(self.admin)?;
        Some(LinkedStamps { checkout, admin })
    }

    fn registered_link(&self, common: &Path) -> Result<(Identity, Identity, File), Error> {
        let (source, admin, dir) = registration(common, &self.path)?;
        if self.source != Some(source) || self.admin != Some(admin) {
            return Err(Changed);
        }
        Ok((source.0, admin.0, dir))
    }

    fn linked(&self, common: &Path) -> Result<(Identity, Identity), Error> {
        let (source, admin, dir) = self.registered_link(common)?;
        for file in ["HEAD.lock", "index.lock", "BISECT_START"] {
            if exists(&dir, file, Kind::File)? {
                return Err(Busy);
            }
        }
        Ok((source, admin))
    }

    /// Names a linked row apart from its HEAD and lock, if both sides of its
    /// registration still agree. Reads only the markers: a list has many rows.
    pub fn linked_id(&self, checkout: &Checkout) -> Option<String> {
        if self.main || self.bare {
            return None;
        }
        let linked = Linked::read(&checkout.layout().common, &self.path).ok()?;
        (self.source == Some(linked.source) && self.admin == Some(linked.admin)).then(|| linked.id())
    }

    /// A locked registration can outlive its volume, or name a directory
    /// now occupied by an unrelated repository.
    pub fn verify_open(&self, checkout: &Checkout) -> Result<(), Error> {
        self.verify(checkout, Verification::Open).map(drop)
    }

    /// For path reservations only. A busy neighbor still occupies its root.
    /// The bare entry names the common directory, never a checkout to open.
    pub fn verify_registration(&self, checkout: &Checkout) -> Result<(), Error> {
        self.verify(checkout, Verification::Registration).map(drop)
    }

    fn verify(&self, checkout: &Checkout, purpose: Verification) -> Result<PathBuf, Error> {
        if self.prunable || self.source != Some(directory_stamp(&self.path)?) {
            return Err(Changed);
        }
        let common = &checkout.layout().common;
        if self.bare {
            if matches!(purpose, Verification::Open) || !self.main || self.path != *common {
                return Err(Changed);
            }
            checkout.verify().map_err(|_| Changed)?;
            return Ok(common.clone());
        }
        let admin = if self.main {
            identity(common)?
        } else {
            match purpose {
                Verification::Open => self.linked(common)?.1,
                Verification::Registration => self.registered_link(common)?.1,
            }
        };
        let target = Checkout::open(&self.path).map_err(|_| Changed)?;
        let layout = target.layout();
        if layout.root != self.path
            || layout.common != *common
            || identity(&layout.private)? != admin
            || self.source != Some(directory_stamp(target.selected())?)
        {
            return Err(Changed);
        }
        Ok(layout.private.clone())
    }
}

fn destination(path: &Path, rows: &[Row], common: &Path) -> Result<Identity, Error> {
    let leaf = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(InvalidDestination)?;
    let parent = path.parent().ok_or(InvalidDestination)?;
    if !path.is_absolute()
        || leaf.trim() != leaf
        || leaf.eq_ignore_ascii_case(".git")
        || leaf.chars().any(char::is_control)
        || path.as_os_str() != parent.join(leaf).as_os_str()
        || path.starts_with(common)
        || rows
            .iter()
            .any(|r| path.starts_with(&r.path) || r.path.starts_with(path))
    {
        return Err(InvalidDestination);
    }
    let id = identity(parent).map_err(|_| InvalidDestination)?;
    match path.symlink_metadata() {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(id),
        Ok(_) => Err(Exists),
        _ => Err(InvalidDestination),
    }
}

fn gitdir(line: &[u8]) -> Option<&Path> {
    let path = line.strip_prefix(b"gitdir: ")?;
    Some(Path::new(std::str::from_utf8(path).ok()?))
}

/// The nearest checkout's gitfile can survive the removal of its private
/// directory. This is a one-way reference, never proof of registration.
pub fn worktree_link(mut start: &Path) -> Option<(&Path, PathBuf)> {
    // The recorded start can outlive a subdirectory. Skip only a missing
    // suffix, stopping at symlinks, inaccessible entries and checkout roots.
    while let Err(error) = start.symlink_metadata() {
        if error.kind() != ErrorKind::NotFound {
            return None;
        }
        start = start.parent()?;
    }
    for root in start.ancestors() {
        let dir = directory(root).ok()?;
        // A .git directory or an unreadable marker stops discovery here.
        let Some(pointer) = marker(&dir, ".git", 8192).ok()? else {
            continue;
        };
        let line = pointer.strip_suffix(b"\n").unwrap_or(&pointer);
        let admin = root.join(gitdir(line.strip_suffix(b"\r").unwrap_or(line))?);
        let worktrees = admin.parent()?;
        if admin.file_name().is_none() || worktrees.file_name()? != "worktrees" {
            return None;
        }
        // Resolve relative paths and aliases without requiring the admin
        // directory (or even worktrees/) to exist.
        return Some((root, worktrees.parent()?.canonicalize().ok()?));
    }
    None
}

// Read only the routing markers before asking Git anything in a linked
// directory. Its private directory must be a direct child of our common
// worktrees directory, pointing back at this exact .git file.
fn registration(common: &Path, path: &Path) -> Result<(Stamp, Stamp, File), Error> {
    let root = directory(path)?;
    let source = stamp(&root.metadata().map_err(|_| Changed)?);
    let pointer = marker(&root, ".git", 8192)?.ok_or(Changed)?;
    let admin = pointer
        .strip_suffix(b"\n")
        .and_then(gitdir)
        .ok_or(Unsupported)?;
    if admin.parent() != Some(common.join("worktrees").as_path()) {
        return Err(Unsupported);
    }
    let dir = directory(admin)?;
    let private = stamp(&dir.metadata().map_err(|_| Changed)?);
    let back = marker(&dir, "gitdir", 8192)?.ok_or(Changed)?;
    if back.strip_suffix(b"\n") != Some(path.join(".git").as_os_str().as_encoded_bytes())
        || marker(&dir, "commondir", 64)?.as_deref() != Some(b"../..\n")
    {
        return Err(Changed);
    }
    Ok((source, private, dir))
}

fn clean(common: &Path, path: &Path, removal: Option<&guard::Frozen>) -> Result<Checkout, Error> {
    let checkout = Checkout::open(path).map_err(|_| Changed)?;
    let layout = checkout.layout();
    if layout.root != path || layout.common != common || layout.private == common {
        return Err(Changed);
    }
    control::check_access(&checkout, access(removal))?;
    if super::read(&checkout)? != Operation::None {
        return Err(Busy);
    }
    let (state, config) = status::read(path, layout, None)?;
    if removal.is_some_and(|frozen| frozen.fingerprint != config) {
        return Err(Changed);
    }
    if state.submodules_unchecked {
        return Err(Unsupported);
    }
    if !state.entries.is_empty() {
        return Err(Dirty);
    }
    // Git's ordinary remove accepts ignored files. Do not pass excludes.
    let listing = control::index_and_others(path)?;
    if listing
        .split_inclusive(|b| *b == 0)
        .any(|line| !line.ends_with(&[0]) || !line.starts_with(b"H "))
    {
        return Err(Dirty);
    }
    checkout.verify().map_err(|_| Changed)?;
    Ok(checkout)
}

fn creation(checkout: &Checkout, commit: &str, branch: Option<(&str, bool)>) -> Result<(), Error> {
    let root = checkout.selected();
    if !head::is_commit_sha(commit) || repo::resolve_commit(root, commit)? != commit {
        return Err(Changed);
    }
    if let Some((name, new_branch)) = branch {
        branch::check_name(root, name)?;
        let full = format!("refs/heads/{name}");
        let refs = refs::read(root)?;
        if new_branch {
            if refs
                .iter()
                .any(|r| branch::conflicts(&r.name, full.as_bytes()))
                || branch::section(&branch::config(root)?, name).is_some()
                || exists(
                    &open_dir(&checkout.layout().common).map_err(|_| Changed)?,
                    &full,
                    Kind::File,
                )?
            {
                return Err(Exists);
            }
        } else if !refs
            .iter()
            .any(|r| r.name == full.as_bytes() && r.oid == commit && r.symbolic.is_none())
            || repo::local_branch_ref(root, name)?.as_ref() != Some(&full)
        {
            return Err(Changed);
        }
        if repo::current_branch_bytes(root)?
            .is_some_and(|current| branch::conflicts(&current, name.as_bytes()))
        {
            return Err(Occupied);
        }
        worktrees::check(checkout, &[&full])?;
    }
    worktree_base::check_checkout(root, commit).map_err(|_| Unsupported)?;
    branch::check_tree(root, commit)?;
    Ok(())
}

// Remove never checks files out. The only possible conversion is a clean
// comparison, guarded by the same frozen settings through Git's own status.
fn access(removal: Option<&guard::Frozen>) -> control::Access {
    if removal.is_some() {
        control::Access::Metadata
    } else {
        control::Access::WorkingTree
    }
}

pub fn preview(checkout: &Checkout, action: &Action) -> Result<Plan, Error> {
    prepare(checkout, action).map(|(plan, _)| plan)
}

fn prepare(checkout: &Checkout, action: &Action) -> Result<(Plan, Option<guard::Frozen>), Error> {
    let (rows, registration) = read(checkout)?;
    let repo = checkout.selected();
    let common = &checkout.layout().common;
    let removal = matches!(action, Action::Remove { .. })
        .then(|| guard::Frozen::capture(repo, checkout.layout()))
        .transpose()?;
    // A linked worktree may activate a different set of hooks or drivers.
    let (git, shown) = guard::command(
        repo,
        &[
            "config",
            "--includes",
            "--name-only",
            "--get-regexp",
            r"^(includeif\.|extensions\.worktreeconfig$|core\.worktree$)",
        ],
    );
    if cmd::lookup(git, shown, 1024, &AtomicBool::new(false), "")?.is_some() {
        return Err(Unsupported);
    }
    if super::git(
        repo,
        &[
            "config",
            "--includes",
            "--type=bool",
            "--default=false",
            "--get",
            "worktree.useRelativePaths",
        ],
    )? != b"false\n"
    {
        return Err(Unsupported);
    }
    if matches!(action, Action::Lock { .. } | Action::Unlock { .. }) {
        control::check_config_and_hooks(checkout, &[], control::Access::Metadata)?;
    } else {
        control::check_access(checkout, access(removal.as_ref()))?;
    }
    let snapshot = crate::snapshot::read_for_index(checkout).map_err(control::Error::from)?;
    if snapshot.operation != Some(Operation::None) {
        return Err(Busy);
    }
    let mut plan = Plan {
        version: snapshot.version,
        action: action.clone(),
        repo: repo.into(),
        path: PathBuf::new(),
        head: String::new(),
        branch: None,
        root: identity(repo)?,
        common: identity(common)?,
        source: None,
        admin: None,
        parent: None,
        registration,
    };
    match action {
        Action::Create { path, commit, .. } | Action::Detach { path, commit } => {
            plan.parent = Some(destination(path, &rows, common)?);
            plan.path = path.clone();
            plan.head = commit.clone();
            let branch = if let Action::Create {
                branch, new_branch, ..
            } = action
            {
                plan.branch = Some(branch.clone());
                Some((branch.as_str(), *new_branch))
            } else {
                None
            };
            creation(checkout, commit, branch)?;
        }
        Action::Lock { id }
        | Action::Unlock { id }
        | Action::Remove { id }
        | Action::Move { id, .. } => {
            let row = rows.iter().find(|r| &r.id == id).ok_or(Changed)?;
            if row.main || row.bare {
                return Err(Main);
            }
            if row.path == repo || row.prunable {
                return Err(Busy);
            }
            if row.locked != matches!(action, Action::Unlock { .. }) {
                return Err(Locked);
            }
            if let Action::Move { path, .. } = action {
                plan.parent = Some(destination(path, &rows, common)?);
            }
            let (source, admin) = row.linked(common)?;
            plan.head = row.head.clone().ok_or(Unsupported)?;
            plan.branch = row.branch.clone();
            if matches!(action, Action::Move { .. } | Action::Remove { .. }) {
                let target = clean(common, &row.path, removal.as_ref())?;
                if identity(&target.layout().private)? != admin {
                    return Err(Changed);
                }
                if matches!(action, Action::Remove { .. }) {
                    remove::check_nested(&row.path)?;
                    remove::check_head(checkout, &plan, Some(&target))?;
                    target.verify().map_err(|_| Changed)?;
                }
            }
            plan.path = row.path.clone();
            plan.source = Some(source);
            plan.admin = Some(admin);
        }
    }
    checkout.verify().map_err(|_| Changed)?;
    if let Some(config) = &removal {
        config.verify().map_err(|_| Changed)?;
    }
    Ok((plan, removal))
}
