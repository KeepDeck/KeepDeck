use super::{content, matches_folder, GitOperations, Pin, Reply};
use crate::domain::wire::{GitConflictOutcome, GitTarget};
use crate::domain::{
    wire::{GitFailure, GitLinked, GitProjectRepository, GitProjectWorktree, GitProjectWorktrees, GitWorktree,
        GitWorktreeAction, GitWorktreePlan, GitWorktreeRequest},
    Approval, Event, Observed, Preview,
};
use keepdeck_git::checkout::{open_if_present, Checkout};
use keepdeck_git::operation::worktree;
use keepdeck_lifecycle_api::{LiveWorkspace, TeamId};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use uuid::Uuid;

pub(super) type Manage = Arc<
    dyn Fn(&GitTarget, u64, &worktree::Plan) -> Result<GitConflictOutcome, GitFailure>
        + Send
        + Sync,
>;

impl GitOperations {
    pub async fn worktrees(
        &self,
        owner: String,
        key: String,
        opening: Option<String>,
    ) -> Result<Vec<GitWorktree>, GitFailure> {
        match self
            .request(|ask| Event::Catalog {
                catalog: super::Catalog::Worktrees { opening },
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Worktrees(list) => Ok(list),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn plan_worktree(
        &self,
        owner: String,
        key: String,
        request: GitWorktreeRequest,
    ) -> Result<Arc<GitWorktreePlan>, GitFailure> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Worktree(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Approved(Approval::Worktree(plan)) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn project_worktrees(&self, owner: String, key: String) -> Result<GitProjectWorktrees, GitFailure> {
        self.project_catalog(|ask| Event::Catalog {
            catalog: super::Catalog::ProjectWorktrees,
            ask,
            owner,
            key,
            roots: (self.latest)(),
        }).await
    }

    pub async fn vacant_project_worktrees(&self, owner: String, selection: u64) -> Result<GitProjectWorktrees, GitFailure> {
        self.project_catalog(|ask| Event::VacantProjectWorktrees {
            ask,
            owner,
            selection,
            roots: (self.latest)(),
        }).await
    }

    async fn project_catalog(&self, event: impl FnOnce(u64) -> Event) -> Result<GitProjectWorktrees, GitFailure> {
        match self.request(event).await? {
            Observed::ProjectWorktrees(catalog) => Ok(catalog),
            _ => Err(GitFailure::Unavailable),
        }
    }
}

impl From<&GitWorktreeAction> for worktree::Action {
    fn from(value: &GitWorktreeAction) -> Self {
        match value {
            GitWorktreeAction::Create {
                path,
                branch,
                commit,
                new_branch,
            } => Self::Create {
                path: path.into(),
                branch: branch.clone(),
                commit: commit.clone(),
                new_branch: *new_branch,
            },
            GitWorktreeAction::Detach { path, commit } => Self::Detach {
                path: path.into(),
                commit: commit.clone(),
            },
            GitWorktreeAction::Move { id, path } => Self::Move {
                id: id.clone(),
                path: path.into(),
            },
            GitWorktreeAction::Remove { id } => Self::Remove { id: id.clone() },
            GitWorktreeAction::Lock { id } => Self::Lock { id: id.clone() },
            GitWorktreeAction::Unlock { id } => Self::Unlock { id: id.clone() },
        }
    }
}

pub fn failure(error: worktree::Error) -> GitFailure {
    use worktree::Error::*;
    match error {
        Main => GitFailure::WorktreeMain,
        Locked => GitFailure::WorktreeLocked,
        Changed => GitFailure::Stale,
        Busy => GitFailure::Busy,
        ExternalFilter => GitFailure::ExternalFilter,
        Dirty => GitFailure::OperationDirty,
        Unsupported => GitFailure::WorktreeUnsupported,
        Unavailable => GitFailure::Unavailable,
        InvalidName => GitFailure::BranchInvalid,
        Occupied => GitFailure::BranchOccupied,
        InvalidDestination => GitFailure::WorktreeDestination,
        Exists => GitFailure::WorktreeExists,
    }
}

fn path(value: &std::path::Path) -> Result<String, GitFailure> {
    value
        .to_str()
        .map(str::to_owned)
        .ok_or(GitFailure::WorktreeUnsupported)
}

pub(super) fn list(pin: &Pin, opening: Option<&str>, cancelled: &AtomicBool) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let rows = content::checked(checkout, cancelled, || {
        let rows = worktree::list(checkout).map_err(failure)?;
        if let Some(id) = opening {
            let row = rows
                .iter()
                .find(|row| row.id == id)
                .ok_or(GitFailure::Stale)?;
            row.verify_open(checkout).map_err(failure)?;
        }
        Ok(rows)
    })?;
    let rows = rows
        .into_iter()
        .map(|r| {
            Ok(GitWorktree {
                registration: r.linked_id(checkout),
                id: r.id,
                path: path(&r.path)?,
                head: r.head,
                branch: r.branch,
                main: r.main,
                bare: r.bare,
                locked: r.locked,
                prunable: r.prunable,
            })
        })
        .collect::<Result<Vec<_>, GitFailure>>()?;
    Ok(Observed::Worktrees(rows))
}

fn physical_directory(path: &Path) -> Result<(u64, u64), GitFailure> {
    path.metadata().ok().filter(|info| info.is_dir())
        .map(|info| (info.dev(), info.ino())).ok_or(GitFailure::Unavailable)
}

pub(super) fn project(
    pin: &Pin,
    project: &LiveWorkspace,
    stamp: fn(&Path) -> Option<String>,
    cancelled: &AtomicBool,
) -> Reply {
    let read = |current_common| {
        let first = Path::new(&project.directory.cwd).canonicalize().ok();
        let mut teams = BTreeMap::<PathBuf, Vec<TeamId>>::new();
        for (id, team) in &project.teams {
            if let Ok(path) = Path::new(&team.cwd).canonicalize() {
                teams.entry(path).or_default().push(id.clone());
            }
        }
        let legacy = project.legacy_git_first.map(|_| (None, &project.directory.cwd, None));
        let sources = legacy.into_iter().chain(project.git_folders.iter().map(|(id, folder)| {
            (Some(id), &folder.directory.cwd, Some(folder))
        }));
        let mut seen = BTreeSet::new();
        let mut catalog = GitProjectWorktrees { repositories: Vec::new(), unavailable: Vec::new() };
        for (id, cwd, folder) in sources {
            if cancelled.load(Ordering::Acquire) {
                return Err(GitFailure::Stale);
            }
            let result = (|| -> Result<Option<GitProjectRepository>, GitFailure> {
                let requested = Path::new(cwd);
                let source = if let Some(folder) = folder {
                    let checkout = Checkout::open(requested).map_err(|_| GitFailure::Unavailable)?;
                    if !matches_folder(&checkout, folder, stamp) {
                        return Err(GitFailure::Unavailable);
                    }
                    checkout
                } else {
                    let Some(checkout) = open_if_present(requested).map_err(|_| GitFailure::Unavailable)? else {
                        return Ok(None);
                    };
                    checkout
                };
                let common = physical_directory(&source.layout().common)?;
                if !seen.insert(common) {
                    return Ok(None);
                }
                let current = Some(common) == current_common;
                let mut worktrees = Vec::new();
                if !current {
                    let root = (source.selected() != source.layout().root)
                        .then(|| Checkout::open(&source.layout().root).map_err(|_| GitFailure::Unavailable))
                        .transpose()?;
                    let checkout = root.as_ref().unwrap_or(&source);
                    if checkout.layout() != source.layout() {
                        return Err(GitFailure::Unavailable);
                    }
                    for row in worktree::list(checkout).map_err(failure)?.into_iter().filter(|row| !row.bare) {
                        if cancelled.load(Ordering::Acquire) {
                            return Err(GitFailure::Stale);
                        }
                        let available = row.verify_registration(checkout).is_ok();
                        worktrees.push(GitProjectWorktree {
                            registration: if available { row.linked_id(checkout) } else { None },
                            path: path(&row.path)?, head: row.head, branch: row.branch,
                            main: row.main, locked: row.locked, available,
                            workspace: available && first.as_ref() == Some(&row.path),
                            teams: if available { teams.get(&row.path).cloned().unwrap_or_default() } else { Vec::new() },
                        });
                    }
                }
                content::verify(&source, cancelled)?;
                Ok(Some(GitProjectRepository {
                    folder_id: id.cloned(), folder_path: cwd.clone(), current, worktrees,
                }))
            })();
            match result {
                Ok(Some(repository)) => catalog.repositories.push(repository),
                Ok(None) => (),
                Err(_) if cancelled.load(Ordering::Acquire) => return Err(GitFailure::Stale),
                Err(_) => catalog.unavailable.push(cwd.clone()),
            }
        }
        Ok(catalog)
    };
    let catalog = if let Some(active) = pin.checkout.get() {
        content::checked(active, cancelled, || read(Some(physical_directory(&active.layout().common)?)))
    } else {
        let destination = pin.destination.get().ok_or(GitFailure::Stale)?;
        destination.verify().map_err(|_| GitFailure::Stale)?;
        let catalog = read(None);
        destination.verify().map_err(|_| GitFailure::Stale)?;
        catalog
    };
    // A catalogue error does not retire the local scope or affect its operations.
    catalog.map(Observed::ProjectWorktrees).map_err(|error| match error {
        GitFailure::Changed => GitFailure::Stale,
        error => error,
    })
}

/// A linked checkout's proof: the project folder it was reached through, held
/// open, and the registration in that folder's repository.
pub(super) struct Picked {
    source: Checkout,
    registration: worktree::Linked,
}

impl Picked {
    pub(super) fn verify(&self) -> Result<(), GitFailure> {
        self.source.verify().map_err(|_| GitFailure::Changed)?;
        self.registration.verify().map_err(|_| GitFailure::Changed)
    }
}

/// Open the row the user picked, or nothing. `source` is the project folder's
/// verified checkout, the only proof of whose registration this may be.
pub(super) fn open_linked(
    pin: &Pin,
    source: Checkout,
    picked: &GitLinked,
) -> Result<Checkout, GitFailure> {
    let common = &source.layout().common;
    let root = Path::new(&picked.path);
    let registration = worktree::Linked::read(common, root).map_err(|_| GitFailure::Changed)?;
    if registration.id() != picked.registration {
        return Err(GitFailure::Changed);
    }
    let checkout = Checkout::open(root).map_err(|_| GitFailure::Changed)?;
    if checkout.selected() != root
        || checkout.layout().root != root
        || checkout.layout().common != *common
    {
        return Err(GitFailure::Changed);
    }
    let linked = Picked { source, registration };
    linked.verify()?;
    pin.linked.set(linked).map_err(|_| GitFailure::Changed)?;
    Ok(checkout)
}

fn prepare(
    checkout: &Checkout,
    version: &str,
    action: &GitWorktreeAction,
) -> Result<worktree::Plan, GitFailure> {
    let plan = worktree::preview(checkout, &action.into()).map_err(failure)?;
    if plan.version != version {
        return Err(GitFailure::Stale);
    }
    Ok(plan)
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: GitWorktreeRequest,
    cancelled: &AtomicBool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let plan = content::checked(checkout, cancelled, || {
        prepare(checkout, &request.version, &request.action)
    })?;
    Ok(Observed::Approved(Approval::Worktree(Arc::new(
        GitWorktreePlan {
            scope,
            token: Uuid::new_v4().to_string(),
            version: request.version,
            action: request.action,
            evidence: plan.evidence(),
            path: path(&plan.path)?,
            branch: plan.branch,
            head: plan.head,
        },
    ))))
}

pub(super) fn confirmed(
    checkout: &Checkout,
    displayed: &GitWorktreePlan,
) -> Result<worktree::Plan, GitFailure> {
    let plan = prepare(checkout, &displayed.version, &displayed.action)?;
    if plan.evidence() != displayed.evidence {
        return Err(GitFailure::Stale);
    }
    Ok(plan)
}
