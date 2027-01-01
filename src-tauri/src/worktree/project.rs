//! Observe a whole selection without changing any checkout. Keep descriptors
//! open across both reads so a replacement cannot recycle a directory's inode.
use super::{
    creation::{dir, directory},
    identity, resolved, DirectoryId, RepoLocks,
};
use crate::fs_beneath::{identity_of, open_dir};
use keepdeck_git::{
    checkout::{open_if_present, read_facts, Checkout, Facts, Kind},
    operation::worktree,
};
use keepdeck_lifecycle::domain::{
    dir::Dir,
    doors::{
        CheckoutHead, FolderCheck, Inspection,
        InspectionError::{self, Busy, Unavailable},
        LinkedIdentity, Observations, Selected, TreeSourceDisk,
    },
    journal::checkout_key,
    world::GitIdentity,
};
use std::{
    collections::BTreeMap,
    fs::File,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

struct Pin {
    path: PathBuf,
    file: File,
    key: DirectoryId,
}

impl Pin {
    fn open(path: &Path) -> Option<Self> {
        let path = path.canonicalize().ok()?;
        let file = open_dir(&path).ok()?;
        let meta = file.metadata().ok()?;
        let key = DirectoryId {
            device: meta.dev(),
            inode: meta.ino(),
        };
        Some(Self { path, file, key })
    }

    fn current(&self, requested: &Path) -> bool {
        requested.canonicalize().is_ok_and(|at| at == self.path)
            && identity(&self.path).is_ok_and(|key| key == self.key)
    }

    fn stamp(&self) -> Result<Option<String>, InspectionError> {
        identity_of(&self.file)
            .map_err(|_| Busy)?
            .map(|value| serde_json::to_string(&value).map_err(|_| Busy))
            .transpose()
    }
}

pub(crate) fn folder_stamp(path: &Path) -> Option<String> {
    Pin::open(path)?.stamp().ok().flatten()
}

/// Prove the source directory without reading sibling registrations that
/// another creation may be writing. The creation door still checks the
/// destination and the full inventory when it holds the repository lock.
pub(crate) fn inspect_tree_source(path: &Dir) -> Result<Option<TreeSourceDisk>, InspectionError> {
    let unavailable = || Unavailable(path.clone());
    let requested = Path::new(path.as_str());
    let selected = Pin::open(requested).ok_or_else(unavailable)?;
    let Some(checkout) = open_if_present(requested).map_err(|_| unavailable())? else {
        return selected.current(requested).then_some(None).ok_or_else(unavailable);
    };
    let layout = checkout.layout();
    let common = Pin::open(&layout.common).ok_or_else(unavailable)?;
    let root = Pin::open(&layout.root).ok_or_else(unavailable)?;
    let linked = (layout.private != layout.common)
        .then(|| worktree::Linked::read(&layout.common, &layout.root))
        .transpose()
        .map_err(|_| unavailable())?;
    let git = GitIdentity {
        root: dir(&root.path).ok_or_else(unavailable)?,
        common: dir(&common.path).ok_or_else(unavailable)?,
        identity: common.stamp()?,
    };
    let key = |pin: &Pin| (pin.key.device, pin.key.inode);
    let source = TreeSourceDisk {
        folder_identity: selected.stamp()?,
        checkout: checkout_key(path, &git.common, key(&common), key(&root)),
        git,
    };
    checkout.verify().map_err(|_| unavailable())?;
    if let Some(linked) = linked {
        linked.verify().map_err(|_| unavailable())?;
    }
    if checkout.selected() != selected.path.as_path()
        || !selected.current(requested)
        || !common.current(&layout.common)
        || !root.current(&layout.root)
    {
        return Err(unavailable());
    }
    Ok(Some(source))
}

/// Names a registration the same way wherever one is shown or checked.
pub(super) fn linked_identity(stamps: worktree::LinkedStamps) -> LinkedIdentity {
    LinkedIdentity {
        checkout: directory(stamps.checkout),
        admin: directory(stamps.admin),
    }
}

struct Folder<'a> {
    path: &'a Dir,
    selected: Pin,
    git: Option<(Facts, Pin)>,
}

impl<'a> Folder<'a> {
    fn read(path: &'a Dir) -> Result<Self, InspectionError> {
        let unavailable = || Unavailable(path.clone());
        let requested = Path::new(path.as_str());
        let selected = Pin::open(requested).ok_or_else(unavailable)?;
        let git = match read_facts(requested).map_err(|_| unavailable())? {
            None => None,
            Some(facts) => {
                let common = Pin::open(&facts.layout.common).ok_or_else(unavailable)?;
                Some((facts, common))
            }
        };
        Ok(Self {
            path,
            selected,
            git,
        })
    }

    fn verify(&self) -> Result<Selected, InspectionError> {
        let unavailable = || Unavailable(self.path.clone());
        let requested = Path::new(self.path.as_str());
        if !self.selected.current(requested) {
            return Err(unavailable());
        }
        let git = if let Some((facts, common)) = &self.git {
            if facts.selected != self.selected.path || !common.current(&facts.layout.common) {
                return Err(unavailable());
            }
            Some(GitIdentity {
                root: dir(&facts.layout.root).ok_or_else(unavailable)?,
                common: dir(&common.path).ok_or_else(unavailable)?,
                identity: common.stamp()?,
            })
        } else {
            None
        };
        Ok(Selected {
            path: self.path.clone(),
            resolved: dir(&self.selected.path).ok_or_else(unavailable)?,
            key: (self.selected.key.device, self.selected.key.inode),
            id: uuid::Uuid::new_v4().to_string(),
            identity: self.selected.stamp()?,
            git,
            linked: self
                .git
                .as_ref()
                .is_some_and(|(facts, _)| facts.kind == Kind::Linked),
        })
    }
}

pub(crate) fn inspect(locks: &RepoLocks, check: &FolderCheck) -> Inspection {
    let folders = check
        .paths
        .iter()
        .map(Folder::read)
        .collect::<Result<Vec<_>, _>>()?;
    // One lock per physical common directory, in the same order as writers.
    // The map orders only the locks. The deck keeps the picker's order.
    let mut repos = BTreeMap::new();
    let mut linked = Vec::new();
    let mut linked_ids = BTreeMap::new();
    let mut checkout_heads = BTreeMap::new();
    for (facts, common) in folders.iter().filter_map(|f| f.git.as_ref()) {
        repos.insert(common.key, None);
        for row in facts.registrations.iter().filter(|row| !row.main) {
            linked.push(dir(&row.path).ok_or(Busy)?);
        }
    }
    // A linked checkout can lose its .git file. Consult reachable known
    // repositories as well, including registrations Git marks prunable.
    if folders.iter().any(|folder| folder.git.is_none()) {
        for known in &check.known {
            // A plain project folder may have gained a repository since
            // boot. A saved checkout root also survives a missing subfolder.
            let open = |path: &Dir| Checkout::open(Path::new(path.as_str())).ok();
            let Some(repo) = open(&known.path)
                .or_else(|| known.git_identity.as_ref().and_then(|git| open(&git.root)))
            else {
                continue;
            };
            let key = identity(&repo.layout().common).map_err(|_| Busy)?;
            if let std::collections::btree_map::Entry::Vacant(slot) = repos.entry(key) {
                let root = Checkout::open(&repo.layout().root).map_err(|_| Busy)?;
                if root.layout() != repo.layout() || repo.verify().is_err() {
                    return Err(Busy);
                }
                slot.insert(Some(root));
            }
        }
    }
    let common: Vec<_> = repos.keys().map(|key| locks.common.for_key(*key)).collect();
    let _guards = common
        .iter()
        .map(|lock| lock.try_read().map_err(|_| Busy))
        .collect::<Result<Vec<_>, _>>()?;
    for repo in repos.values().flatten() {
        for row in worktree::list(repo)
            .map_err(|_| Busy)?
            .into_iter()
            .filter(|row| !row.main)
        {
            let path = dir(&row.path).ok_or(Busy)?;
            linked.push(resolved(&path).map_err(|_| Busy)?);
        }
    }
    let bases = check
        .bases
        .iter()
        .map(|base| resolved(base).map_err(|_| Unavailable(base.clone())))
        .collect::<Result<_, _>>()?;
    for folder in &folders {
        let current = read_facts(Path::new(folder.path.as_str()))
            .map_err(|_| Unavailable(folder.path.clone()))?;
        if current.as_ref() != folder.git.as_ref().map(|(facts, _)| facts) {
            return Err(Unavailable(folder.path.clone()));
        }
        for row in current
            .iter()
            .flat_map(|facts| &facts.registrations)
            .filter(|row| !row.bare)
        {
            let root = dir(&row.path).ok_or(Busy)?;
            if let Some(stamps) = row.linked {
                linked_ids.insert(root.clone(), linked_identity(stamps));
            }
            checkout_heads.insert(
                root,
                CheckoutHead {
                    branch: row.branch.clone(),
                    head: row.head.clone(),
                },
            );
        }
    }
    // Keep the new picks pinned until after resolving old attachments.
    // Unavailable old folders can still be compared by saved identity.
    let known_keys = check
        .known
        .iter()
        .filter_map(|known| {
            let key = identity(Path::new(known.path.as_str())).ok()?;
            Some((known.path.clone(), (key.device, key.inode)))
        })
        .collect();
    let selected = folders
        .iter()
        .map(Folder::verify)
        .collect::<Result<_, _>>()?;
    Ok(Observations {
        known_keys,
        selected,
        linked,
        linked_ids,
        checkout_heads,
        bases,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        list_worktrees,
        tests::{git, project_repo},
    };
    use super::*;
    use keepdeck_lifecycle::domain::world::ProjectFolder;
    use std::{fs, os::unix::fs::symlink, sync::TryLockError};

    #[test]
    fn checks_the_selected_subdirectory_and_both_repositories_without_reordering() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path().canonicalize().unwrap();
        let first = project_repo(&base, "first");
        let second = project_repo(&base, "second");
        let sub = second.join("sub");
        let plain = base.join("notes");
        let alias = base.join("alias");
        fs::create_dir(&sub).unwrap();
        fs::create_dir(&plain).unwrap();
        symlink(&sub, &alias).unwrap();
        let paths = [&sub, &first, &second, &plain, &alias]
            .map(|path| dir(path).unwrap())
            .to_vec();
        let mut check = FolderCheck {
            paths,
            known: vec![ProjectFolder::legacy(dir(&alias).unwrap(), None)],
            bases: vec![],
        };
        let locks = RepoLocks::default();
        for _ in 0..2 {
            let facts = inspect(&locks, &check).unwrap();
            assert!(facts.selected.iter().map(|row| &row.path).eq(&check.paths));
            let selected = |at: &Path| {
                facts
                    .selected
                    .iter()
                    .find(|f| f.path == dir(at).unwrap())
                    .unwrap()
            };
            assert_eq!(selected(&sub).resolved, dir(&sub).unwrap());
            assert_eq!(selected(&sub).key, selected(&alias).key);
            assert_eq!(facts.known_keys[&dir(&alias).unwrap()], selected(&sub).key);
            assert_ne!(
                facts.known_keys[&dir(&alias).unwrap()],
                selected(&plain).key
            );
            assert_eq!(selected(&sub).git, selected(&second).git);
            assert_eq!(
                selected(&sub).git.as_ref().unwrap().root,
                dir(&second).unwrap()
            );
            assert_ne!(selected(&first).git, selected(&second).git);
            assert!(selected(&plain).git.is_none());
            check.paths.reverse();
        }
        let lock = locks.for_repo(&first).unwrap();
        let guard = lock.write().unwrap();
        assert_eq!(inspect(&locks, &check), Err(Busy));
        let first = dir(&first).unwrap();
        let source = inspect_tree_source(&first).unwrap().unwrap();
        let destination = dir(&base.join("next")).unwrap();
        let plan = super::super::creation::probe(&first, &destination, "next", None).unwrap();
        assert_eq!(source.checkout, plan.checkout_key(&first));
        drop(guard);

        // A listing in progress admits the check and still keeps writers out.
        let rows = list_worktrees(Path::new(first.as_str()), None, &locks, || {
            let facts = inspect(&locks, &check).expect("checked beside a listing");
            assert!(facts.selected.iter().any(|row| row.path == first));
            assert!(matches!(lock.try_write(), Err(TryLockError::WouldBlock)));
            None
        });
        assert_eq!(rows.unwrap().len(), 1);

        let old = Folder::read(&check.paths[3]).unwrap();
        fs::rename(&plain, base.join("away")).unwrap();
        assert_eq!(
            inspect(&locks, &check),
            Err(Unavailable(dir(&plain).unwrap()))
        );
        fs::create_dir(&plain).unwrap();
        assert_eq!(old.verify(), Err(Unavailable(dir(&plain).unwrap())));
    }

    #[test]
    fn a_lost_git_marker_still_has_a_registration_in_a_known_repository() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path().canonicalize().unwrap();
        let main = project_repo(&base, "main");
        let linked = base.join("linked");
        git(
            &main,
            &["worktree", "add", "-qb", "other", linked.to_str().unwrap()],
        );
        let path = dir(&linked).unwrap();
        let known = ProjectFolder::legacy(dir(&main).unwrap(), None);
        let check = FolderCheck {
            paths: vec![path.clone()],
            known: vec![known],
            bases: vec![],
        };
        let locks = RepoLocks::default();
        assert!(inspect(&locks, &check).unwrap().selected[0].linked);
        fs::rename(linked.join(".git"), base.join("marker")).unwrap();
        let facts = inspect(&locks, &check).unwrap();
        assert!(facts.selected[0].git.is_none());
        assert!(facts.linked.contains(&path));
        assert!(!linked.join(".git").exists());
        assert_eq!(fs::read_to_string(linked.join("README.md")).unwrap(), "hi");
    }
}
