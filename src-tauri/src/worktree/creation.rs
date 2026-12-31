//! Pin the source and destination before journaling. Only the worker that
//! actually ran a successful add can attest to the new registration.
use super::{
    add_worktree_with_base, identity, place_taken, resolve_base, resolved, DirectoryId, RepoLocks,
};
use keepdeck_git::{
    checkout::Checkout,
    operation::{branch, worktree},
    provenance, worktree_base,
};
use keepdeck_lifecycle::domain::{
    dir::Dir,
    doors::{CreateError, Created, Probe, ProbeFailure, Protection},
    journal::{Birth, CreationIssue, CreationPlan, Directory, Ticket},
};
use std::{collections::BTreeSet, fs, os::unix::fs::MetadataExt, path::Path, time::UNIX_EPOCH};

fn dir(path: &Path) -> Option<Dir> {
    let name = path.to_str()?;
    let dir = Dir::new(name);
    (dir.as_str() == name && path.is_absolute()).then_some(dir)
}

fn stamp(path: &Path) -> Option<Directory> {
    let meta = path.symlink_metadata().ok()?;
    let created = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|t| (t.as_secs(), t.subsec_nanos()));
    meta.is_dir().then_some(Directory {
        device: meta.dev(),
        inode: meta.ino(),
        created,
    })
}

fn key(path: &Path) -> Option<(u64, u64)> {
    identity(path).ok().map(|id| (id.device, id.inode))
}

pub(crate) fn probe(repo: &Dir, at: &Dir, name: &str, base: Option<&str>) -> Probe {
    use ProbeFailure::{Taken, Unavailable};
    let checkout = Checkout::open(Path::new(repo.as_str())).map_err(|_| Unavailable)?;
    let root = &checkout.layout().root;
    branch::check_name(root, name).map_err(|_| Unavailable)?;
    let destination = resolved(at).map_err(|_| Unavailable)?;
    if place_taken(root, Path::new(destination.as_str()), name) {
        return Err(Taken);
    }
    let (commit, base_ref) = resolve_base(root, base, None).map_err(|_| Unavailable)?;
    let common = &checkout.layout().common;
    let plan = CreationPlan {
        attempt: uuid::Uuid::new_v4().to_string(),
        common: dir(common).ok_or(Unavailable)?,
        common_id: key(common).ok_or(Unavailable)?,
        root_id: key(root).ok_or(Unavailable)?,
        destination,
        commit,
        base_ref,
    };
    checkout.verify().map_err(|_| Unavailable)?;
    Ok(Box::new(plan))
}

fn source(ticket: &Ticket, plan: &CreationPlan) -> Option<Checkout> {
    let selected = Checkout::open(Path::new(ticket.repo.as_str())).ok()?;
    let layout = selected.layout();
    if dir(&layout.common)? != plan.common
        || key(&layout.common)? != plan.common_id
        || key(&layout.root)? != plan.root_id
        || resolved(&ticket.path).ok()? != plan.destination
    {
        return None;
    }
    let root = Checkout::open(&layout.root).ok()?;
    selected.verify().ok()?;
    Some(root)
}

// Git may silently omit broken administrative records from its listing.
fn registrations(checkout: &Checkout) -> Option<Vec<worktree::Row>> {
    let rows = worktree::list(checkout).ok()?;
    let count = match fs::read_dir(checkout.layout().common.join("worktrees")) {
        Ok(entries) => entries
            .map(|e| e.map(|_| 1usize))
            .sum::<std::io::Result<usize>>()
            .ok()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(_) => return None,
    };
    if rows.len() != count + 1 {
        return None;
    }
    for row in &rows {
        row.verify_open(checkout).ok()?;
    }
    Some(rows)
}

fn available(source: &Checkout, at: &Dir, protected: &Protection) -> Option<()> {
    for path in &protected.paths {
        if at.overlaps(&resolved(path).ok()?) {
            return None;
        }
    }
    for base in &protected.bases {
        if at.contains(&resolved(base).ok()?) {
            return None;
        }
    }
    let mut checked = BTreeSet::new();
    for repo in std::iter::once(source.selected())
        .chain(protected.repositories.iter().map(|p| Path::new(p.as_str())))
    {
        let project = Checkout::open(repo).ok()?;
        if checked.insert(project.layout().common.clone()) {
            let root = Checkout::open(&project.layout().root).ok()?;
            for row in registrations(&root)? {
                if at.overlaps(&dir(&row.path)?) {
                    return None;
                }
            }
        }
        project.verify().ok()?;
    }
    Some(())
}

fn confirm(
    ticket: &Ticket,
    plan: &CreationPlan,
    before: Directory,
    made_directory: bool,
) -> Option<Box<Birth>> {
    let checkout = source(ticket, plan)?;
    let root = checkout.selected();
    let path = Path::new(plan.destination.as_str());
    let row = registrations(&checkout)?
        .into_iter()
        .find(|row| row.path == path && !row.main)?;
    if row.head.as_deref() != Some(&plan.commit) || row.branch.as_deref() != Some(&ticket.branch) {
        return None;
    }
    let linked = Checkout::open(path).ok()?;
    let admin = stamp(&linked.layout().private)?;
    let branch_observation = provenance::created_branch_observations(root, path)
        .ok()
        .and_then(|found| found.into_iter().find(|(name, _)| name == &ticket.branch))
        .map(|(_, token)| token)
        .filter(|token| {
            provenance::observation(&checkout, &ticket.branch, &plan.commit).as_ref() == Some(token)
        });
    row.verify_open(&checkout).ok()?;
    linked.verify().ok()?;
    checkout.verify().ok()?;
    if before != stamp(path)? {
        return None;
    }
    Some(Box::new(Birth {
        checkout: before,
        admin,
        made_directory,
        branch_observation,
    }))
}

pub(crate) fn create(locks: &RepoLocks, ticket: &Ticket, protected: &Protection) -> Created {
    use CreateError::Refused;
    let changed = || Refused("git_worktree_changed".into());
    let plan = ticket.plan.as_deref().ok_or_else(changed)?;
    if ticket.birth.is_some() || ticket.issue.is_some() {
        return Err(changed());
    }
    let lock = locks.common.for_key(DirectoryId {
        device: plan.common_id.0,
        inode: plan.common_id.1,
    });
    let _guard = lock.write().expect("repository lock poisoned");
    let checkout = source(ticket, plan).ok_or_else(changed)?;
    let root = checkout.selected();
    let path = Path::new(plan.destination.as_str());
    branch::check_name(root, &ticket.branch).map_err(|_| changed())?;
    if place_taken(root, path, &ticket.branch) {
        return Err(changed());
    }
    worktree_base::check_checkout(root, &plan.commit).map_err(|error| {
        Refused(
            match error {
                worktree_base::CheckoutError::Replaced => "git_base_replaced",
                worktree_base::CheckoutError::Unavailable => "git_base_unavailable",
            }
            .into(),
        )
    })?;
    available(&checkout, &plan.destination, protected).ok_or_else(changed)?;
    fs::create_dir_all(path.parent().ok_or_else(changed)?).map_err(|e| Refused(e.to_string()))?;
    let made_directory = match fs::create_dir(path) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(e) => return Err(Refused(e.to_string())),
    };
    let before = stamp(path).ok_or_else(changed)?;
    checkout.verify().map_err(|_| changed())?;
    if resolved(&ticket.path).ok().as_ref() != Some(&plan.destination)
        || place_taken(root, path, &ticket.branch)
    {
        return Err(changed());
    }
    add_worktree_with_base(
        root,
        path,
        &ticket.branch,
        &plan.commit,
        plan.base_ref.as_deref(),
    )?;
    confirm(ticket, plan, before, made_directory).ok_or_else(|| CreateError::Uncertain {
        issue: CreationIssue::Verification,
        reason: "git_worktree_changed".into(),
    })
}
