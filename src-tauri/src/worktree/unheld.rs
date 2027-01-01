//! An explicit removal names a listing observation. No creation receipt
//! is needed, and this route never removes branches or prunes registrations.
use super::{
    creation::{changed, dir, stamp, Inventory},
    RepoLocks,
};
use keepdeck_git::{
    checkout::Checkout,
    operation::{worktree, Operation},
    repo, snapshot, worktree as git,
};
use keepdeck_lifecycle::domain::{
    dir::Dir,
    doors::{Protection, UnheldTarget},
};
use sha2::{Digest, Sha256};
use std::path::Path;

pub(crate) enum Action {
    Tag,
    Remove,
}

struct Observed {
    selection: String,
    row: worktree::Row,
    snapshot: snapshot::Snapshot,
}

pub(super) struct Listing {
    source: Checkout,
    root: Checkout,
    inventory: Inventory,
}

impl Listing {
    pub(super) fn read(source: Checkout, holds: &Protection) -> Option<Self> {
        let root = Checkout::open(&source.layout().root).ok()?;
        let inventory = Inventory::read(&root, holds, Some(root.selected()))?;
        Some(Self {
            source,
            root,
            inventory,
        })
    }

    fn observe(&self, path: &Dir, shown: Option<usize>) -> Option<Observed> {
        let Self {
            source,
            root,
            inventory,
        } = self;
        let rows = inventory.intersecting(path)?;
        let [row] = rows.as_slice() else { return None };
        if row.main || row.bare || row.locked || row.prunable || dir(&row.path)? != *path {
            return None;
        }
        row.verify_open(root).ok()?;
        let count = match shown {
            Some(count) => count,
            None => {
                worktree::check_nested(&row.path).ok()?;
                git::changed_entries(&row.path).ok()?
            }
        };
        let linked = Checkout::open(&row.path).ok()?;
        let snapshot = snapshot::read_for_index(&linked).ok()?;
        let status = &snapshot.status;
        if snapshot.operation != Some(Operation::None)
            || status.submodules_unchecked
            || status.branch.as_deref() != row.branch.as_deref().map(str::as_bytes)
            || status.detached != row.branch.is_none()
            || status.oid != row.head
            || status.entries.is_empty() != (count == 0)
        {
            return None;
        }
        let head = row.head.as_ref()?;
        if let Some(branch) = &row.branch {
            let name = format!("refs/heads/{branch}");
            snapshot
                .refs
                .as_ref()?
                .iter()
                .find(|r| r.name == name.as_bytes() && r.symbolic.is_none() && r.oid == *head)?;
        }

        // Row.id and Snapshot.version use per-process seeds. Persist the
        // directories on both ends of the registration, including birth times,
        // so even remove + add at the same path and commit invalidates consent.
        let pinned = |path: &Path| {
            let id = stamp(path)?;
            id.created?;
            Some(id)
        };
        let common = &source.layout().common;
        let data = serde_json::to_vec(&(
            "unheld-v1",
            source.selected(),
            pinned(source.selected())?,
            root.selected(),
            pinned(root.selected())?,
            common,
            pinned(common)?,
            path,
            pinned(&row.path)?,
            pinned(&linked.layout().private)?,
            &row.branch,
            head,
            count,
            snapshot.changes_id(),
        ))
        .ok()?;
        row.verify_open(root).ok()?;
        linked.verify().ok()?;
        source.verify().ok()?;
        Some(Observed {
            selection: format!("{:x}", Sha256::digest(data)),
            row: row.clone(),
            snapshot,
        })
    }

    pub(super) fn selection(&self, shown: &git::WorktreeInfo, count: usize) -> Option<String> {
        if shown.locked
            || shown.prunable
            || shown.head.is_none()
            || shown.detached != shown.branch.is_none()
        {
            return None;
        }
        let observed = self.observe(&dir(&shown.path)?, Some(count))?;
        (shown.head == observed.row.head && shown.branch == observed.row.branch)
            .then_some(observed.selection)
    }
}

pub(crate) fn apply(
    locks: &RepoLocks,
    target: &UnheldTarget,
    action: Action,
) -> Result<(), String> {
    let source = Checkout::open(Path::new(target.repo.as_str())).map_err(|_| changed())?;
    let common = &source.layout().common;
    let lock = locks
        .common
        .for_key(super::identity(common).map_err(|_| changed())?);
    let _guard = lock.write().expect("repository lock poisoned");
    source.verify().map_err(|_| changed())?;
    if target
        .common
        .as_ref()
        .is_some_and(|expected| dir(common).as_ref() != Some(expected))
    {
        return Err(changed());
    }
    let at = Path::new(target.path.as_str());
    let listing = Listing::read(source, &target.protected).ok_or_else(changed)?;
    let current = listing.observe(&target.path, None).ok_or_else(changed)?;
    let dirty = !current.snapshot.status.entries.is_empty();
    if current.selection != target.selection
        || current.row.branch.is_none() != target.tag.is_some()
        || (dirty && !target.discard)
    {
        return Err(changed());
    }
    let root = listing.root.selected();
    let head = current.row.head.as_deref().ok_or_else(changed)?;
    match action {
        Action::Tag => {
            let tag = target.tag.as_deref().ok_or_else(changed)?;
            repo::create_ref(root, &format!("refs/tags/{tag}"), head).map_err(|e| e.to_string())
        }
        Action::Remove => {
            if let Some(tag) = &target.tag {
                let name = format!("refs/tags/{tag}");
                let refs = current.snapshot.refs.as_ref().ok_or_else(changed)?;
                if !refs
                    .iter()
                    .any(|r| r.name == name.as_bytes() && r.symbolic.is_none() && r.oid == head)
                {
                    return Err(changed());
                }
            }
            git::remove(root, at, target.discard && dirty).map_err(|e| e.to_string())
        }
    }
}
