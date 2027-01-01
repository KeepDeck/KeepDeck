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
fn registrations(checkout: &Checkout, destination: Option<&Path>) -> Option<Vec<worktree::Row>> {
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
        if destination.is_some_and(|at| row.path == checkout.selected() || row.path == at) {
            row.verify_open(checkout).ok()?;
        } else {
            row.verify_registration(checkout).ok()?;
        }
    }
    // Include branch, HEAD and directory identities in the stability check.
    (worktree::list(checkout).ok()? == rows).then_some(rows)
}

// Other projects must stay clear throughout add. In the source Git we
// expect no overlap before add and exactly the new registration afterwards.
fn intersecting(source: &Checkout, at: &Dir, protected: &Protection) -> Option<Vec<worktree::Row>> {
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
    let mut checked = BTreeSet::from([source.layout().common.clone()]);
    for repo in &protected.repositories {
        let project = Checkout::open(Path::new(repo.as_str())).ok()?;
        if checked.insert(project.layout().common.clone()) {
            let root = Checkout::open(&project.layout().root).ok()?;
            for row in registrations(&root, None)? {
                if at.overlaps(&dir(&row.path)?) {
                    return None;
                }
            }
        }
        project.verify().ok()?;
    }
    let mut found = Vec::new();
    for row in registrations(source, Some(Path::new(at.as_str())))? {
        if at.overlaps(&dir(&row.path)?) {
            found.push(row);
        }
    }
    Some(found)
}

fn registration(
    ticket: &Ticket,
    plan: &CreationPlan,
    before: &Directory,
    protected: &Protection,
) -> Option<(Checkout, worktree::Row, Directory)> {
    let checkout = source(ticket, plan)?;
    let path = Path::new(plan.destination.as_str());
    let rows = intersecting(&checkout, &plan.destination, protected)?;
    let [row] = rows.as_slice() else { return None };
    if row.main
        || row.path != path
        || row.head.as_deref() != Some(&plan.commit)
        || row.branch.as_deref() != Some(&ticket.branch)
    {
        return None;
    }
    let linked = Checkout::open(path).ok()?;
    let admin = stamp(&linked.layout().private)?;
    row.verify_open(&checkout).ok()?;
    linked.verify().ok()?;
    checkout.verify().ok()?;
    if *before != stamp(path)? {
        return None;
    }
    Some((checkout, row.clone(), admin))
}

fn confirm(
    ticket: &Ticket,
    plan: &CreationPlan,
    before: Directory,
    made_directory: bool,
    protected: &Protection,
) -> Option<Box<Birth>> {
    let (checkout, _, admin) = registration(ticket, plan, &before, protected)?;
    let root = checkout.selected();
    let path = Path::new(plan.destination.as_str());
    let branch_observation = provenance::created_branch_observations(root, path)
        .ok()
        .and_then(|found| found.into_iter().find(|(name, _)| name == &ticket.branch))
        .map(|(_, token)| token)
        .filter(|token| {
            provenance::observation(&checkout, &ticket.branch, &plan.commit).as_ref() == Some(token)
        });
    Some(Box::new(Birth {
        checkout: before,
        admin,
        made_directory,
        branch_observation,
    }))
}

fn changed() -> String {
    "git_worktree_changed".into()
}

fn verified(
    ticket: &Ticket,
    plan: &CreationPlan,
    birth: &Birth,
    protected: &Protection,
) -> Result<(Checkout, worktree::Row), String> {
    if birth.checkout.created.is_none() || birth.admin.created.is_none() {
        return Err(changed());
    }
    let (checkout, row, admin) =
        registration(ticket, plan, &birth.checkout, protected).ok_or_else(changed)?;
    if admin != birth.admin {
        return Err(changed());
    }
    Ok((checkout, row))
}

pub(crate) fn verify(locks: &RepoLocks, ticket: &Ticket, protected: &Protection) -> Result<(), String> {
    let plan = ticket.plan.as_deref().ok_or_else(changed)?;
    let birth = ticket.birth.as_deref().ok_or_else(changed)?;
    let lock = locks.common.for_key(DirectoryId {
        device: plan.common_id.0,
        inode: plan.common_id.1,
    });
    let _guard = lock.read().expect("repository lock poisoned");
    verified(ticket, plan, birth, protected).map(drop)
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
    if !intersecting(&checkout, &plan.destination, protected)
        .ok_or_else(changed)?
        .is_empty()
    {
        return Err(changed());
    }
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
    confirm(ticket, plan, before, made_directory, protected).ok_or_else(|| CreateError::Uncertain {
        issue: CreationIssue::Verification,
        reason: "git_worktree_changed".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktree::tests::{git, git_at, plan, project_repo};

    #[test]
    fn a_reused_path_and_branch_do_not_recover_a_replaced_checkout() {
        let home = tempfile::tempdir().unwrap();
        let repo = project_repo(home.path(), "repo");
        let path = home.path().join("linked");
        let protected = Protection::default();
        let mut ticket = plan(&repo, &path, "review", None).unwrap();
        ticket.birth = Some(create(&RepoLocks::default(), &ticket, &protected).unwrap());
        let restored: Ticket = serde_json::from_slice(&serde_json::to_vec(&ticket).unwrap()).unwrap();
        let locks = RepoLocks::default();
        verify(&locks, &restored, &protected).unwrap();
        git(&repo, &["worktree", "remove", path.to_str().unwrap()]);
        git(&repo, &["worktree", "add", path.to_str().unwrap(), "review"]);
        assert!(verify(&locks, &restored, &protected).is_err());
    }

    #[test]
    fn confirmation_needs_matching_reflogs_only_for_the_branch_observation() {
        let home = tempfile::tempdir().unwrap();
        let repo = project_repo(home.path(), "repo");
        let protected = Protection::default();
        let path = home.path().join("without");
        git(&repo, &["config", "core.logAllRefUpdates", "false"]);
        let ticket = plan(&repo, &path, "without", None).unwrap();
        let birth = create(&RepoLocks::default(), &ticket, &protected).unwrap();
        assert!(birth.branch_observation.is_none());
        assert!(keepdeck_git::repo::branch_exists(&repo, "without").unwrap());

        // Pin both ref writes to the same second. A normal add can cross a
        // second boundary, in which case provenance deliberately returns None.
        git(&repo, &["config", "core.logAllRefUpdates", "true"]);
        let path = home.path().join("with");
        let ticket = plan(&repo, &path, "with", None).unwrap();
        let pinned = ticket.plan.as_deref().unwrap();
        fs::create_dir(&path).unwrap();
        let before = stamp(&path).unwrap();
        git_at(
            &repo,
            1_700_000_000,
            &[
                "worktree",
                "add",
                "--no-track",
                "-b",
                "with",
                "--",
                path.to_str().unwrap(),
                &pinned.commit,
            ],
        );
        let birth = confirm(&ticket, pinned, before, true, &protected).unwrap();
        let expected =
            provenance::observation(&Checkout::open(&repo).unwrap(), "with", &pinned.commit)
                .unwrap();
        assert_eq!(birth.branch_observation, Some(expected));
    }
}
