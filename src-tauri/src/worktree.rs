//! Worktree delivery layer: bridges the `keepdeck-git` domain crate to the
//! app. Clean-architecture boundary — this adapter depends on `keepdeck-git`,
//! never the reverse.
//!
//! The webview reads through the `worktree_*` query
//! commands (probe, inspect, list, branches). The lifecycle machine's git
//! doors create and remove worktrees and branches, each one step of an
//! operation it journaled. WHEN to create or remove is the machine's alone.
//! Every write takes the repository's lock ([`RepoLocks`], Tauri managed
//! state), since concurrent git writes race on the shared `.git` locks.

pub(crate) mod creation;
pub(crate) mod project;
mod managed;
pub(crate) mod unheld;
pub(crate) use managed::{execute_worktree, manage_worktree, resolved};

use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, RwLock, TryLockError};

use crate::keyed_locks::{KeyedLocks, PoisonPolicy};
use keepdeck_fsm_runtime::request::Response;
use keepdeck_git::{branch, checkout, head, operation::{self, worktree::Listed}, provenance, repo, worktree, worktree_base};
use keepdeck_git_operations::domain::wire::{GitFailure, GitTarget};
use keepdeck_git_operations::infrastructure::Write as GitWrite;
use keepdeck_lifecycle::domain::doors::{CreateError, LinkedKey, Protection};
use keepdeck_lifecycle::domain::journal::CreationIssue;
use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle::domain::machine::{Event, WriteTarget};
use keepdeck_lifecycle::domain::model::{Answer, Refusal};
use keepdeck_lifecycle::infrastructure::requester::{Requester, Writing};
use serde::Serialize;

/// A symlink or another spelling of the same Git directory must take the
/// same lock. Git reports a common directory even inside a linked checkout.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct DirectoryId {
    device: u64,
    inode: u64,
}

fn identity(path: &Path) -> std::io::Result<DirectoryId> {
    let meta = path.metadata()?;
    if !meta.is_dir() {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    Ok(DirectoryId { device: meta.dev(), inode: meta.ino() })
}

/// Shared refs and worktree changes take the common directory exclusively.
/// An index write shares that lock and excludes only its own private directory.
/// A listing shares it as well, so a check of the same repository can run beside it.
/// The main checkout uses the same directory in both roles, hence two maps.
///
/// Two agents spawning at once would otherwise race on the repo's `.git`
/// config/ref locks; we hold the repo's lock across the add so they queue.
/// Clonable handle (the map is shared behind an `Arc`) so a command can move
/// one into the blocking task that does the git work.
///
/// Poison is HARD: a panicked `git worktree add` may have left the repo's
/// shared `.git` state half-written, and the next holder cannot prove it
/// fresh — so the poison surfaces instead of being walked into. (The
/// complementary Recover policy and why the two must not merge: see
/// [`crate::keyed_locks`].)
#[derive(Clone)]
pub struct RepoLocks {
    common: KeyedLocks<DirectoryId, RwLock<()>>,
    private: KeyedLocks<DirectoryId>,
}

impl Default for RepoLocks {
    fn default() -> Self {
        Self {
            common: KeyedLocks::new(PoisonPolicy::Hard),
            private: KeyedLocks::new(PoisonPolicy::Hard),
        }
    }
}

impl RepoLocks {
    fn for_repo(&self, repo: &Path) -> Result<Arc<RwLock<()>>, String> {
        let common = head::git_common_dir(repo).map_err(|e| e.to_string())?;
        self.for_common_dir(&common)
    }

    fn for_common_dir(&self, common: &Path) -> Result<Arc<RwLock<()>>, String> {
        Ok(self.common.for_key(identity(common).map_err(|e| e.to_string())?))
    }

    /// Called inside the blocking worker after confirmation. The closure
    /// rechecks the checkout and expected index against external Git writers
    /// and finishes its cleanup before the lifecycle hold is released.
    pub(crate) fn with_write<T>(
        &self,
        machine: &Requester,
        target: &GitTarget,
        generation: u64,
        kind: GitWrite<'_>,
        write: impl FnOnce() -> Result<T, GitFailure>,
    ) -> Result<T, GitFailure> {
        let linked = target.linked.as_ref().map(|picked| linked_dir(&picked.path, &kind)).transpose()?;
        let (shared_dir, private_dir, root) = match kind {
            GitWrite::Submodule { parent, relative, child } => {
                let path = parent.root.join(relative);
                let nested = Dir::new(path.to_str().ok_or(GitFailure::OperationUnsupported)?);
                if child.is_some_and(|layout| layout.root != path) {
                    return Err(GitFailure::Stale);
                }
                // Across both checkouts acquire common locks before private
                // locks, in directory identity order within each group.
                let ids = |get: fn(&keepdeck_git::layout::Layout) -> &Path| {
                    let mut keys = std::iter::once(parent).chain(child)
                        .map(|layout| identity(get(layout)).map_err(|_| GitFailure::Stale))
                        .collect::<Result<Vec<_>, _>>()?;
                    keys.sort_unstable();
                    keys.dedup();
                    Ok::<_, GitFailure>(keys)
                };
                let common: Vec<_> = ids(|l| &l.common)?.into_iter().map(|id| self.common.for_key(id)).collect();
                let private: Vec<_> = ids(|l| &l.private)?.into_iter().map(|id| self.private.for_key(id)).collect();
                let _refs = common.iter().map(|l| l.try_write().map_err(lock_failure)).collect::<Result<Vec<_>, _>>()?;
                let _indices = private.iter().map(|l| l.try_lock().map_err(lock_failure)).collect::<Result<Vec<_>, _>>()?;
                let resolved = managed::resolved(&nested).map_err(|_| GitFailure::Busy)?;
                if resolved != nested {
                    return Err(GitFailure::Stale);
                }
                let registration = registered(&parent.common, &parent.root);
                let reply = tokio::runtime::Handle::current().block_on(machine.request(|ask| {
                    let (workspace, folder_id) = (target.workspace.clone(), target.folder_id.clone());
                    let (relative, resolved) = (relative.into(), Some(resolved));
                    match linked {
                        Some(dir) => Event::BeginLinkedWrite {
                            ask, workspace, folder_id, generation, dir, target: WriteTarget::Nested { relative, resolved },
                        },
                        None => Event::BeginNestedWrite {
                            ask, workspace, team: target.team.as_ref().map(|t| t.id.clone()), folder_id, generation,
                            registration: registration.clone(), relative, resolved,
                        },
                    }
                }));
                let (permit, protected) = match reply {
                    Response::Replied(Answer::NestedLease { permit, protected }) => (permit, protected),
                    Response::Replied(Answer::Refused { refusal: Refusal::Busy | Refusal::LocationHeld }) => return Err(GitFailure::Busy),
                    Response::Replied(Answer::Refused { .. }) => return Err(GitFailure::Revoked),
                    _ => return Err(GitFailure::Unavailable),
                };
                let _writing = Writing { machine, permit };
                if registered(&parent.common, &parent.root) != registration {
                    return Err(GitFailure::Stale);
                }
                for dir in protected {
                    if nested.contains(&managed::resolved(&dir).map_err(|_| GitFailure::Busy)?) {
                        return Err(GitFailure::Busy);
                    }
                }
                return write();
            }
            GitWrite::Setup(dir) => (dir, dir, None),
            GitWrite::Index(layout) | GitWrite::Resolution(layout) | GitWrite::Shared(layout, _) => {
                (layout.common.as_path(), layout.private.as_path(), Some(layout.root.as_path()))
            }
        };
        let common = self.common.for_key(identity(shared_dir).map_err(|_| GitFailure::Unavailable)?);
        let private = self.private.for_key(identity(private_dir).map_err(|_| GitFailure::Unavailable)?);
        let (_shared, _exclusive) = match kind {
            GitWrite::Index(_) | GitWrite::Resolution(_) => {
                (Some(common.try_read().map_err(lock_failure)?), None)
            }
            GitWrite::Setup(_) | GitWrite::Shared(_, _) | GitWrite::Submodule { .. } => (None, Some(common.try_write().map_err(lock_failure)?)),
        };
        let _index = private.try_lock().map_err(lock_failure)?;
        let found = || root.and_then(|root| registered(shared_dir, root));
        let registration = found();
        let reply = tokio::runtime::Handle::current().block_on(machine.request(|ask| {
            let (workspace, folder_id) = (target.workspace.clone(), target.folder_id.clone());
            let claim = match kind {
                GitWrite::Shared(_, claim) => claim,
                GitWrite::Setup(_) => keepdeck_lifecycle_api::BranchClaim {
                    changes_attachment: true,
                    ..Default::default()
                },
                _ => Default::default(),
            };
            match linked {
                Some(dir) => Event::BeginLinkedWrite { ask, workspace, folder_id, generation, dir, target: WriteTarget::Root(claim) },
                None => Event::BeginRootWrite {
                    ask, workspace, team: target.team.as_ref().map(|team| team.id.clone()), folder_id, generation,
                    registration: registration.clone(), claim,
                },
            }
        }));
        let permit = match reply {
            Response::Replied(Answer::Leased { permit }) => permit,
            Response::Replied(Answer::Refused { refusal: Refusal::Busy }) => return Err(GitFailure::Busy),
            Response::Replied(Answer::Refused { refusal: Refusal::LocationHeld }) => return Err(GitFailure::BranchReserved),
            Response::Replied(Answer::Refused { .. }) => return Err(GitFailure::Revoked),
            _ => return Err(GitFailure::Unavailable),
        };
        let _writing = Writing { machine, permit };
        // Our locks do not stop another Git from making it again meanwhile.
        if found() != registration {
            return Err(GitFailure::Stale);
        }
        write()
    }
}

/// What names the linked checkout that stands at `root` now. None for a main
/// checkout, and for a link that cannot be proved.
pub(crate) fn registered(common: &Path, root: &Path) -> Option<LinkedKey> {
    let linked = operation::worktree::Linked::read(common, root).ok()?;
    Some(project::linked_identity(linked.stamps()).key())
}

/// The directory the lifecycle holds must be the checkout being written.
fn linked_dir(picked: &str, kind: &GitWrite<'_>) -> Result<Dir, GitFailure> {
    let root = match kind {
        GitWrite::Index(layout) | GitWrite::Resolution(layout) | GitWrite::Shared(layout, _) => &layout.root,
        GitWrite::Submodule { parent, .. } => &parent.root,
        GitWrite::Setup(_) => return Err(GitFailure::Revoked),
    };
    let dir = Dir::new(picked);
    if root != Path::new(picked) {
        return Err(GitFailure::Stale);
    }
    // Dir trims. Holding a neighbour would leave this checkout unprotected.
    (dir.as_str() == picked).then_some(dir).ok_or(GitFailure::WorktreeUnsupported)
}

fn lock_failure<T>(error: TryLockError<T>) -> GitFailure {
    match error {
        TryLockError::WouldBlock => GitFailure::Busy,
        TryLockError::Poisoned(_) => GitFailure::Unavailable,
    }
}

/// What the UI learns about a chosen working directory before spawning, to drive
/// the worktree nudge and to pin a base commit for the batch.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoInfo {
    /// Whether the directory is inside a git work tree.
    pub is_repo: bool,
    /// The current `HEAD` commit SHA, when it is a repo.
    pub head: Option<String>,
    /// The current branch, or `None` if detached / not a repo.
    pub branch: Option<String>,
}

/// What the UI learns about a candidate worktree PATH typed in the "+ Agent"
/// dialog, to drive its live location hint ([F2], the per-agent worktree/main
/// choice). Mirrors [`RepoInfo`]'s role for the workspace working directory.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathProbe {
    /// Whether the path exists on disk (distinguishes "new worktree" from a
    /// folder that's already there).
    pub exists: bool,
    /// Whether it's a git work tree we could attach an agent to instead of
    /// creating one.
    pub is_worktree: bool,
    /// Whether an existing, non-worktree directory is empty. A worktree can be
    /// created INTO an empty dir (git allows it), but not into a non-empty one —
    /// so an empty existing folder is usable while a non-empty one is blocked.
    pub empty: bool,
    /// The branch checked out there, when it is a worktree on a branch.
    pub branch: Option<String>,
}

/// Probe a candidate worktree path for the agent dialog's live hint. Never
/// errors: an unusable path simply reports `exists: false`. `(async)`: it
/// stats the filesystem and shells out to git — off the main thread.
#[tauri::command(async)]
pub fn worktree_probe(path: String) -> PathProbe {
    let path = Path::new(&path);
    let exists = path.exists();
    // The ROOT only: a subdirectory of a repo is "inside a work tree" too, but
    // attaching an agent there would put it on the main branch with no
    // isolation — the opposite of what picking a worktree means.
    let is_worktree = exists && repo::is_worktree_root(path);
    // Only relevant for an existing non-worktree dir: is it empty (usable) or not.
    let empty = exists
        && !is_worktree
        && std::fs::read_dir(path)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
    let branch = if is_worktree {
        repo::current_branch(path).ok().flatten()
    } else {
        None
    };
    PathProbe {
        exists,
        is_worktree,
        empty,
        branch,
    }
}

/// The repo's local branch names — the options behind the "+ Agent" dialog's
/// base-branch picker. The most likely base leads: the repo's default branch
/// (the remote HEAD) when it exists locally, else the checked-out branch;
/// the rest stay alphabetical. Errors (not a repo, git failure) surface to
/// the caller, which flattens them to "no list" and degrades the picker to a
/// plain input. `(async)`: it shells out to git — off the main thread.
#[tauri::command(async)]
pub fn worktree_branches(repo: String) -> Result<Vec<String>, String> {
    let path = Path::new(&repo);
    if !repo::is_git_repo(path) {
        return Err(format!("not a git repository: {repo}"));
    }
    base_branch_options(path)
}

/// [`worktree_branches`] body: the alphabetical local list with the best base
/// candidate pinned first — the default branch if it names a local branch
/// (you can't base a worktree on a ref that only exists on the remote), else
/// the current one. No candidate (detached HEAD, no remote) = plain list.
fn base_branch_options(path: &Path) -> Result<Vec<String>, String> {
    let list = repo::list_branches(path).map_err(|e| e.to_string())?;
    let pin = repo::default_branch(path)
        .ok()
        .flatten()
        .filter(|name| list.iter().any(|b| b == name))
        .or_else(|| repo::current_branch(path).ok().flatten());
    Ok(branch::pin_first(list, pin.as_deref()))
}

/// One of a repository's checkouts, as the Workspaces window lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedWorktree {
    /// A confirmation can refer only to this observed checkout.
    pub selection: Option<String>,
    /// The linked registration this row shows. None when it cannot be proved.
    pub registration: Option<LinkedKey>,
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub detached: bool,
    pub locked: bool,
    /// Its directory is gone; only git's record of it is left.
    pub prunable: bool,
    /// Entries `git status` calls changed — `None` when that could not be
    /// asked (a directory that is gone, a git that failed). Never a silent 0.
    pub changed: Option<usize>,
}

/// Checkouts of `repo` with their uncommitted changes. By default this includes
/// the main checkout. A reachable directory outside Git has no rows.
/// `(async)`: it shells out to git per row.
#[tauri::command(async)]
pub fn worktree_list(
    repo: String,
    linked_only: Option<bool>,
    locks: tauri::State<'_, RepoLocks>,
    lifecycle: tauri::State<'_, crate::lifecycle::Lifecycle>,
) -> Result<Vec<ListedWorktree>, String> {
    list_worktrees(Path::new(&repo), linked_only, &locks, || {
        let states = lifecycle.requester().machine().state();
        let protected = keepdeck_lifecycle::domain::machine::queries::unheld_protection(
            &states.borrow().value, &keepdeck_lifecycle::domain::dir::Dir::new(&repo),
        );
        protected
    })
}

/// [`worktree_list`] body.
fn list_worktrees(
    repo: &Path,
    linked_only: Option<bool>,
    locks: &RepoLocks,
    protection: impl FnOnce() -> Option<Protection>,
) -> Result<Vec<ListedWorktree>, String> {
    let Some(checkout) = checkout::open_if_present(repo).map_err(|error| format!("{error:?}"))? else {
        return Ok(Vec::new());
    };
    let lock = locks.for_common_dir(&checkout.layout().common)?;
    // Keeps refs and registrations still while reading. A removal checks the
    // selection again under the exclusive lock.
    let _guard = lock.read().expect("repository lock poisoned");
    let protected = protection();
    let rows = operation::worktree::listed(&checkout).map_err(|error| format!("{error:?}"))?;
    let listing = protected.as_ref().and_then(|holds| unheld::Listing::read(checkout, holds));
    let linked_only = linked_only.unwrap_or_default();
    Ok(rows
        .into_iter()
        .filter(|Listed { row, .. }| !row.bare && (!linked_only || !row.main))
        .map(|Listed { row, linked }| {
            let changed = if row.prunable || !row.path.exists() {
                None
            } else {
                worktree::changed_entries(&row.path).ok()
            };
            let selection = listing.as_ref().and_then(|list| list.selection(&row, changed?));
            ListedWorktree {
                selection,
                registration: linked.map(|stamps| project::linked_identity(stamps).key()),
                path: row.path.to_string_lossy().into_owned(),
                detached: row.branch.is_none(),
                branch: row.branch,
                head: row.head,
                locked: row.locked,
                prunable: row.prunable,
                changed,
            }
        })
        .collect())
}

/// Inspect a working directory: is it a git repo, and if so its `HEAD`/branch.
/// Never errors — a non-repo simply reports `is_repo: false`. `(async)`: it
/// shells out to git — off the main thread.
#[tauri::command(async)]
pub fn worktree_inspect(path: String) -> RepoInfo {
    let path = Path::new(&path);
    if !repo::is_git_repo(path) {
        return RepoInfo {
            is_repo: false,
            head: None,
            branch: None,
        };
    }
    RepoInfo {
        is_repo: true,
        head: repo::resolve_commit(path, "HEAD").ok(),
        branch: repo::current_branch(path).ok().flatten(),
    }
}

/// The commit a new worktree starts at, and the local branch it was picked
/// as, if one was.
///
/// The base is ALWAYS pinned to a commit sha — a picked branch NAME must not
/// flow into `worktree add -b` verbatim: git would record a name-sourced
/// creation, which reflog provenance deliberately refuses to trust, and the
/// born branch would never be attributed back to its worktree at close time.
/// Pinning also keeps a whole batch on one commit even if the base moves
/// mid-batch. The local branch identity is retained separately in a private
/// base ref for dynamic fork-point resolution.
fn resolve_base(repo_path: &Path, base: Option<&str>, base_branch: Option<&str>) -> Result<(String, Option<String>), String> {
    let base_rev = base.map(str::trim).filter(|s| !s.is_empty());
    let has_explicit_base = base_rev.is_some();
    let base_rev = base_rev.unwrap_or("HEAD");
    let named_branch = base_branch.map(str::trim).filter(|branch| !branch.is_empty());
    let base_branch_rev = named_branch.unwrap_or(base_rev);
    let base_branch_ref = repo::local_branch_ref(repo_path, base_branch_rev)
        .map_err(|e| format!("cannot identify base branch: {e}"))?;
    if named_branch.is_some() && base_branch_ref.is_none() {
        return Err(format!("cannot identify local base branch '{base_branch_rev}'"));
    }
    let base = repo::resolve_commit(repo_path, base_rev).map_err(|e| match base_rev {
        "HEAD" if !has_explicit_base => e.to_string(),
        rev => format!("cannot resolve base '{rev}': {e}"),
    })?;
    Ok((base, base_branch_ref))
}

// ── The lifecycle machine's git doors ───────────────────────────────────
//
// Each is one step of an operation the machine journaled, carried out under
// the repository's lock. They decide nothing: what to create or remove, and
// with what consent, is the machine's plan.

/// Whether something is on disk at a candidate place: a folder with anything
/// in it, or a branch of that name. An empty folder is a free place, as git
/// can create a worktree into one. A git that cannot answer says "taken" —
/// a place is never handed out on a guess.
pub(crate) fn place_taken(repo: &Path, path: &Path, branch: &str) -> bool {
    let folder = path.exists() && std::fs::read_dir(path).map(|mut entries| entries.next().is_some()).unwrap_or(true);
    folder || repo::branch_exists(repo, branch).unwrap_or(true)
}

/// The branches born in a checkout, read from its reflog — before it is
/// removed, which erases that evidence. A checkout that is not there is an
/// error: the plan then records it absent.
pub(crate) fn born_branches(locks: &RepoLocks, repo_path: &Path, path: &Path) -> Result<Vec<(String, String)>, String> {
    let lock = locks.for_repo(repo_path)?;
    let _guard = lock.write().expect("repository lock poisoned");
    if !path.exists() && is_registered_worktree(repo_path, path) != Some(true) {
        return Err(format!("{} is not a checkout of {}", path.display(), repo_path.display()));
    }
    provenance::created_branch_observations(repo_path, path).map_err(|e| e.to_string())
}

/// Once Git has started, even an error can leave user changes in the
/// checkout. Preserve the registration and branch for reconciliation.
fn add_worktree_with_base(
    repo_path: &Path,
    path: &Path,
    branch: &str,
    base_commit: &str,
    base_branch_ref: Option<&str>,
) -> Result<(), CreateError> {
    worktree::add(repo_path, path, branch, base_commit)
        .map_err(|error| CreateError::Uncertain { issue: CreationIssue::Add, reason: error.to_string() })?;
    worktree_base::record(path, base_commit, base_branch_ref, &format!("refs/heads/{branch}"))
        .map_err(|error| CreateError::Uncertain { issue: CreationIssue::Metadata, reason: error.to_string() })
}

/// Whether `path` is currently one of `repo_path`'s registered worktrees, or
/// `None` when that cannot be established.
///
/// The comparison itself belongs to `keepdeck_git` — it is the same one git's
/// administrative records need, and a third variant written here was exactly the
/// kind of duplication that drifts. This adds only the three-valued reading:
/// `None` is deliberately NOT `Some(false)`, because `git worktree list` drops an
/// entry whose admin record it cannot read while still exiting 0, so "absent from
/// the listing" is evidence of deregistration only when the listing was sound.
fn is_registered_worktree(repo_path: &Path, path: &Path) -> Option<bool> {
    match worktree::is_registered(repo_path, path) {
        Ok(registered) => Some(registered),
        Err(e) => {
            log::warn!(
                "worktree: can't list the worktrees of {} ({e}); \
                 the registration of {} is unknown",
                repo_path.display(),
                path.display()
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use keepdeck_lifecycle::domain::{dir::Dir, doors::Protection, journal::Ticket};

    pub(super) fn plan(repo: &Path, path: &Path, branch: &str, base: Option<&str>) -> Result<Ticket, CreateError> {
        let repo = Dir::new(repo.to_str().unwrap());
        let path = Dir::new(path.to_str().unwrap());
        let plan = creation::probe(&repo, &path, branch, base).map_err(|e| CreateError::Refused(format!("{e:?}")))?;
        Ok(Ticket { repo, path, branch: branch.into(), base: base.map(str::to_owned), plan: Some(plan), birth: None, issue: None })
    }

    fn create_by_ticket(locks: &RepoLocks, repo: &Path, path: &Path, branch: &str, base: Option<&str>) -> keepdeck_lifecycle::domain::doors::Created {
        creation::create(locks, &plan(repo, path, branch, base)?, &Protection::default())
    }

    #[test]
    fn probe_flags_a_missing_path_as_new() {
        // A path that doesn't exist → "new worktree" territory, no branch.
        let missing = std::env::temp_dir().join("keepdeck-probe-absent-a9f3c1");
        let _ = std::fs::remove_dir_all(&missing);
        let p = worktree_probe(missing.to_string_lossy().into_owned());
        assert!(!p.exists);
        assert!(!p.is_worktree);
        assert!(!p.empty);
        assert_eq!(p.branch, None);
    }

    #[test]
    fn probe_flags_an_existing_empty_dir_as_usable() {
        // An existing EMPTY dir is fine — git can create a worktree into it.
        let dir = std::env::temp_dir().join("keepdeck-probe-empty-7c2b40");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = worktree_probe(dir.to_string_lossy().into_owned());
        assert!(p.exists);
        assert!(!p.is_worktree);
        assert!(p.empty);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn probe_flags_an_existing_nonempty_dir_as_blocked() {
        // A non-empty non-worktree dir can't host a worktree → not empty.
        let dir = std::env::temp_dir().join("keepdeck-probe-nonempty-3d19aa");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("file.txt"), "x").unwrap();
        let p = worktree_probe(dir.to_string_lossy().into_owned());
        assert!(p.exists);
        assert!(!p.is_worktree);
        assert!(!p.empty);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Run a git command in `dir`, asserting it succeeds (test setup helper).
    pub(super) fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?} failed in {}", dir.display());
    }

    /// A throwaway repo with one commit, for the branch-collision tests.
    fn init_repo(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "keepdeck-free-branch-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        configure_repo(&dir);
        dir
    }

    fn init_sha256_repo(label: &str) -> Option<PathBuf> {
        let dir = std::env::temp_dir().join(format!(
            "keepdeck-free-branch-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["init", "-q", "--object-format=sha256"])
            .status()
            .expect("run git init");
        if !status.success() {
            let _ = std::fs::remove_dir_all(&dir);
            eprintln!("git does not support SHA-256 repositories; skipping");
            return None;
        }
        configure_repo(&dir);
        Some(dir)
    }

    fn configure_repo(dir: &Path) {
        git(dir, &["config", "user.email", "test@keepdeck.ai"]);
        git(dir, &["config", "user.name", "KeepDeck Test"]);
        // The machine's global excludes must not reach into the stand.
        git(dir, &["config", "core.excludesfile", ""]);
        std::fs::write(dir.join("README.md"), "hi").unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-q", "-m", "init"]);
    }

    #[test]
    fn base_branch_options_pin_the_default_else_the_current_branch() {
        let repo = init_repo("branch-order");
        let current = git_out(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
            .trim()
            .to_string();
        git(&repo, &["branch", "alpha"]);
        git(&repo, &["branch", "zeta"]);

        // No remote HEAD → the checked-out branch leads, the rest alphabetical.
        let opts = base_branch_options(&repo).unwrap();
        assert_eq!(opts, [current.clone(), "alpha".to_string(), "zeta".to_string()]);

        // A remote HEAD naming a LOCAL branch outranks the checked-out one…
        git(&repo, &["update-ref", "refs/remotes/origin/zeta", "HEAD"]);
        git(
            &repo,
            &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/zeta"],
        );
        assert_eq!(base_branch_options(&repo).unwrap()[0], "zeta");

        // …but a default with no local branch falls back to the current one.
        git(&repo, &["update-ref", "refs/remotes/origin/ghost", "HEAD"]);
        git(
            &repo,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/ghost",
            ],
        );
        assert_eq!(base_branch_options(&repo).unwrap()[0], current);

        let _ = std::fs::remove_dir_all(&repo);
    }


    /// A repo with a `kd/<label>` branch checked out in a sibling worktree.
    fn repo_with_worktree(label: &str) -> (PathBuf, PathBuf, String) {
        let repo = init_repo(label);
        let branch = format!("kd/{label}/1");
        let wt = repo.with_file_name(format!(
            "{}-wt",
            repo.file_name().unwrap().to_string_lossy()
        ));
        let _ = std::fs::remove_dir_all(&wt);
        git(&repo, &["worktree", "add", "-q", "-b", &branch, wt.to_str().unwrap()]);
        (repo, wt, branch)
    }

    #[test]
    fn standalone_worktree_observes_on_recovery_and_respects_common_locks_and_aliases() {
        use keepdeck_git::{checkout::Checkout, operation::worktree::{list, preview, Action}};
        use keepdeck_lifecycle::domain::dir::Dir;
        use keepdeck_lifecycle_api::worktree::{Failure, Status};
        use std::os::unix::fs::symlink;

        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let repo = root.join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        configure_repo(&repo);
        let checkout = Checkout::open(&repo).unwrap();
        let linked = root.join("linked");
        let commit = git_out(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
        let create = preview(&checkout, &Action::Detach { path: linked.clone(), commit }).unwrap();
        let ticket = managed::ticket(&create).unwrap();
        let locks = RepoLocks::default();
        let common = locks.for_repo(&repo).unwrap();
        let read = common.read().unwrap();
        assert_eq!(execute_worktree(&locks, &ticket, false, &[]), Err(Failure::Busy));
        drop(read);
        assert_eq!(execute_worktree(&locks, &ticket, true, &[]), Ok(Status::Unknown));
        assert!(!linked.exists());
        let alias = root.join("alias");
        symlink(&linked, &alias).unwrap();
        let protected = [Dir::new(alias.join("pending").to_str().unwrap())];
        assert_eq!(execute_worktree(&locks, &ticket, false, &protected), Err(Failure::PathUnresolved));
        assert!(!linked.exists());
        assert_eq!(execute_worktree(&locks, &ticket, false, &[]), Ok(Status::Completed));
        assert_eq!(execute_worktree(&locks, &ticket, true, &[]), Ok(Status::Completed));
        // From a linked checkout the ticket holds the registration a listing
        // shows for it, and runs only while that one stands there.
        let own = Checkout::open(&linked).unwrap();
        let row = operation::worktree::listed(&checkout).unwrap().into_iter().find(|r| r.row.path == linked).unwrap();
        let plan = preview(&own, &Action::Detach { path: root.join("second"), commit: row.row.head.unwrap() }).unwrap();
        let second = managed::ticket(&plan).unwrap();
        assert_eq!(second.repo_link, row.linked.map(|stamps| project::linked_identity(stamps).key()));
        assert!(second.repo_link.is_some());
        let replaced = keepdeck_lifecycle_api::worktree::Ticket {
            repo_link: Some(LinkedKey { admin: "0:0".into(), ..second.repo_link.clone().unwrap() }), ..second.clone()
        };
        assert_eq!(execute_worktree(&locks, &replaced, false, &[]), Err(Failure::Stale));
        assert_eq!(execute_worktree(&locks, &second, false, &[]), Ok(Status::Completed));
        let id = list(&checkout).unwrap().into_iter().find(|r| r.path == linked).unwrap().id;
        let dest = root.join("moved");
        let moving = preview(&checkout, &Action::Move { id, path: dest.clone() }).unwrap();
        let ticket = managed::ticket(&moving).unwrap();
        let unrelated = root.join("archived");
        symlink(root.join("offline"), &unrelated).unwrap();
        let archived = [Dir::new(unrelated.to_str().unwrap())];
        assert_eq!(execute_worktree(&locks, &ticket, false, &archived), Err(Failure::PathUnresolved));
        assert_eq!(execute_worktree(&locks, &ticket, false, &protected), Err(Failure::Busy));
        let parent = root.join("parent");
        symlink(&root, &parent).unwrap();
        let pending = [Dir::new(parent.join("moved").to_str().unwrap())];
        assert_eq!(execute_worktree(&locks, &ticket, false, &pending), Err(Failure::Busy));
        assert_eq!(execute_worktree(&locks, &ticket, true, &[]), Ok(Status::Unknown));
        assert!(linked.exists() && !dest.exists());
        std::fs::write(linked.join("untracked"), "keep").unwrap();
        assert_eq!(execute_worktree(&locks, &ticket, false, &[]), Err(Failure::Dirty));
        assert_eq!(std::fs::read(linked.join("untracked")).unwrap(), b"keep");
    }

    /// The answer to a new project on `folder`. None once the machine commands
    /// the page to add it: the answer then waits for a page to save it.
    async fn create_project(machine: &Requester, folder: &Path) -> Option<Response<Answer>> {
        use keepdeck_lifecycle::domain::{command::Cmd, ids::WorkspaceId, machine::snapshot::snapshot, model::Intent};
        let workspace = WorkspaceId("late".into());
        let intent = Intent::CreateWorkspace {
            workspace: workspace.clone(), name: "late".into(),
            folders: vec![folder.to_str().unwrap().into()], worktree_base: None,
        };
        let mut states = machine.machine().state();
        tokio::select! {
            reply = machine.request(|ask| Event::Intent { ask, intent }) => Some(reply),
            commanded = states.wait_for(|at| snapshot(&at.value).commands.iter().any(|due| {
                matches!(&due.cmd, Cmd::AddWorkspace { workspace: added, .. } if *added == workspace)
            })) => {
                commanded.unwrap();
                None
            }
        }
    }

    #[tokio::test]
    async fn index_writes_exclude_aliases_and_shared_refs_but_not_a_linked_index() {
        use crate::lifecycle::{testing::{attached, claimed, deck, NoStores}, AppDoors, Lifecycle};
        use crate::session_machine::SessionMachine;
        use keepdeck_git::layout::discover;
        use keepdeck_pty_sessions::domain::sessions::STOP_GRACE;
        use keepdeck_lifecycle::domain::{
            command::Revision, dir::Dir, machine::{start::{StartFacts, StartWorkspace}, Load},
        };

        let home = tempfile::tempdir().unwrap();
        let (repo, linked, _) = repo_with_worktree("index-locks");
        let alias = home.path().join("alias");
        std::os::unix::fs::symlink(&repo, &alias).unwrap();
        let locks = RepoLocks::default();
        // A new project is inspected under the locks the writes hold.
        let doors = AppDoors::new(SessionMachine::start(STOP_GRACE), locks.clone(), Arc::new(NoStores));
        let lifecycle = Lifecycle::start(Arc::new(doors), claimed(home.path()));
        let machine = lifecycle.requester();
        let mut deck = deck();
        let mut roots = std::collections::BTreeMap::new();
        let template = deck.workspaces.pop().unwrap();
        for path in [&repo, &linked] {
            let mut row = template.clone();
            row.id.0 = path.file_name().unwrap().to_string_lossy().into_owned();
            let assigned = if path == &repo { &alias } else { path };
            row.folders[0].path = Dir::new(assigned.to_str().unwrap());
            row.teams.clear();
            row.panes.clear();
            roots.insert(row.id.clone(), StartWorkspace {
                archived: None, instance: "test".into(), assigned_at: Revision(0),
                folders: attached(row.folders[0].path.as_str(), 0), teams: Default::default(),
            });
            deck.workspaces.push(row);
        }
        let starts = StartFacts {
            seq: 1, deck_rev: Revision(0), active: None, catalog_ready: true, context_ready: true,
            workspaces: roots, panes: Default::default(),
        };
        let target = |index: usize| GitTarget {
            workspace: deck.workspaces[index].id.clone(), instance: "test".into(), assigned_at: 0, team: None, folder_id: Some("root".into()), linked: None,
        };
        let (main, other) = (target(0), target(1));
        let reply = machine.request(|ask| Event::Handshake { ask, deck, load: Load::Loaded, starts: Some(starts) }).await;
        assert!(matches!(reply, Response::Replied(Answer::Booted { .. })));
        let states = machine.machine().state();
        let generation = |target: &GitTarget| states.borrow().value.live_roots().0[&target.workspace].folders["root"].generation;
        let (first, second) = (generation(&main), generation(&other));
        let (started, ready) = tokio::sync::oneshot::channel();
        let (finish, wait) = std::sync::mpsc::channel();
        let worker = {
            let (locks, machine, target) = (locks.clone(), machine.clone(), main.clone());
            let layout = discover(&repo).unwrap();
            let index = layout.private.join("index");
            let approved = std::fs::read(&index).unwrap();
            tokio::task::spawn_blocking(move || {
                locks.with_write(&machine, &target, first, GitWrite::Index(&layout), || {
                    started.send(()).unwrap();
                    wait.recv().unwrap();
                    // Only the publisher can validate its inputs against other processes.
                    if std::fs::read(index).unwrap() == approved {
                        Ok(())
                    } else {
                        Err(GitFailure::Stale)
                    }
                })
            })
        };
        ready.await.unwrap();
        let common = locks.for_repo(&linked).unwrap();
        assert!(matches!(common.try_write(), Err(TryLockError::WouldBlock)));
        let duplicate = discover(&alias).unwrap();
        let sibling = discover(&linked).unwrap();
        let nested_target = main.clone();
        let check = {
            let (locks, machine) = (locks.clone(), machine.clone());
            tokio::task::spawn_blocking(move || {
                let check = |target, generation, kind| {
                    locks.with_write(&machine, target, generation, kind, || Ok(()))
                };
                assert_eq!(
                    check(&main, first, GitWrite::Index(&duplicate)),
                    Err(GitFailure::Busy)
                );
                assert_eq!(
                    check(&other, second, GitWrite::Shared(&sibling, Default::default())),
                    Err(GitFailure::Busy)
                );
                assert_eq!(check(&other, second, GitWrite::Index(&sibling)), Ok(()));
            })
        };
        check.await.unwrap();
        std::fs::write(repo.join("README.md"), "external edit").unwrap();
        git(&alias, &["add", "README.md"]);
        finish.send(()).unwrap();
        assert_eq!(worker.await.unwrap(), Err(GitFailure::Stale));
        assert!(common.try_write().is_ok());
        let mut states = states;
        states.wait_for(|at| at.value.writers.is_empty()).await.unwrap();
        let lib = repo.join("lib");
        let vendor = lib.join("vendor");
        std::fs::create_dir_all(&vendor).unwrap();
        git(&lib, &["init", "-q"]);
        // Its own repository: the write of `lib` takes no lock of it, so only
        // the hold on `lib` covers it.
        git(&vendor, &["init", "-q"]);
        let parent = discover(&repo).unwrap();
        let child = discover(&lib).unwrap();
        let late_lib = home.path().join("late-lib");
        let late_vendor = home.path().join("late-vendor");
        let write = {
            let (machine, late_vendor) = (machine.clone(), late_vendor.clone());
            tokio::task::spawn_blocking(move || {
                let kind = GitWrite::Submodule { parent: &parent, relative: "lib", child: Some(&child) };
                locks.with_write(&machine, &nested_target, first, kind, || {
                    // The original workspace uses one alias. Others appear after
                    // the protected set was handed to this writer.
                    std::os::unix::fs::symlink(&child.root, &late_lib).unwrap();
                    std::os::unix::fs::symlink(child.root.join("vendor"), &late_vendor).unwrap();
                    let runtime = tokio::runtime::Handle::current();
                    // `lib` itself cannot even be read under this write's lock.
                    let read = runtime.block_on(create_project(&machine, &late_lib));
                    assert!(matches!(read, Some(Response::Replied(Answer::Refused { refusal: Refusal::Busy }))), "{read:?}");
                    let held = runtime.block_on(create_project(&machine, &late_vendor));
                    assert!(matches!(held, Some(Response::Replied(Answer::Refused { refusal: Refusal::LocationHeld }))), "{held:?}");
                    for layout in [&parent, &child] {
                        let common = locks.for_repo(&layout.root).unwrap();
                        let private = locks.private.for_key(identity(&layout.private).unwrap());
                        assert!(matches!(common.try_read(), Err(TryLockError::WouldBlock)));
                        assert!(matches!(private.try_lock(), Err(TryLockError::WouldBlock)));
                    }
                    Ok(())
                })
            })
        };
        write.await.unwrap().unwrap();
        states.wait_for(|at| at.value.writers.is_empty()).await.unwrap();
        // Released, the same directory is taken.
        assert!(create_project(&machine, &late_vendor).await.is_none());
        std::fs::remove_dir_all(linked).unwrap();
        std::fs::remove_dir_all(repo).unwrap();
    }

    /// Like [`git`], but with the committer date — and so every reflog entry
    /// the command writes — pinned to `ts`. Provenance pairs creation
    /// timestamps with checkout entries, so a test must keep "created
    /// elsewhere" out of the same second as "checked out here": unpinned,
    /// this whole setup runs inside one second and manufactures the exact
    /// collision the attribution declines to resolve.
    pub(super) fn git_at(dir: &Path, ts: u64, args: &[&str]) {
        let status = std::process::Command::new("git")
            .env("GIT_COMMITTER_DATE", format!("{ts} +0000"))
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?} failed in {}", dir.display());
    }

    /// Stdout of a git query in `repo` (assertion helper).
    fn git_out(repo: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .output()
            .expect("run git");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    use keepdeck_lifecycle::domain::doors::UnheldTarget;
    use unheld::Action::{Remove, Tag};

    fn selected(repo: &Path, path: &Path, discard: bool) -> UnheldTarget {
        let path = path.canonicalize().unwrap();
        let selection = list_worktrees(repo, None, &RepoLocks::default(), || Some(Protection::default())).unwrap().into_iter()
            .find(|row| Path::new(&row.path) == path).and_then(|row| row.selection).unwrap_or_default();
        UnheldTarget {
            repo: Dir::new(repo.to_str().unwrap()), common: Some(Dir::new(repo.canonicalize().unwrap().join(".git").to_str().unwrap())),
            path: Dir::new(path.to_str().unwrap()), selection, tag: None, discard, protected: Protection::default(),
        }
    }

    fn remove_planned_checkout(locks: &RepoLocks, repo: &Path, path: &Path, discard: bool) -> Result<(), String> {
        unheld::apply(locks, &selected(repo, path, discard), Remove)
    }

    #[test]
    fn unheld_consent_does_not_follow_a_recreated_checkout_or_new_changes() {
        let locks = RepoLocks::default();
        let (repo, wt, branch) = repo_with_worktree("unheld-replacement");
        let before = selected(&repo, &wt, false);
        assert!(!before.selection.is_empty());
        let serialized = serde_json::to_vec(&before).unwrap();
        git(&repo, &["worktree", "remove", wt.to_str().unwrap()]);
        git(&repo, &["worktree", "add", "-q", wt.to_str().unwrap(), &branch]);
        let replay = serde_json::from_slice(&serialized).unwrap();
        assert!(unheld::apply(&locks, &replay, Remove).is_err());
        assert_eq!(std::fs::read(wt.join("README.md")).unwrap(), b"hi");

        let draft = wt.join("draft");
        std::fs::write(&draft, "early").unwrap();
        let dirty = selected(&repo, &wt, true);
        assert!(!dirty.selection.is_empty());
        std::fs::write(&draft, "later edits").unwrap();
        assert!(unheld::apply(&locks, &dirty, Remove).is_err());
        assert_eq!(std::fs::read(&draft).unwrap(), b"later edits");
        let mut current = selected(&repo, &wt, true);
        let alias = repo.join("alias");
        std::os::unix::fs::symlink(&wt, &alias).unwrap();
        current.protected.paths.push(Dir::new(alias.join("subdir").to_str().unwrap()));
        assert!(unheld::apply(&locks, &current, Remove).is_err());
        assert_eq!(std::fs::read(&draft).unwrap(), b"later edits");
        let list = list_worktrees(&repo, None, &locks, || Some(current.protected.clone())).unwrap();
        assert!(list.iter().all(|row| row.selection.is_none()));
        current.protected.paths.clear();
        let other = init_repo("other-unheld");
        git(&other, &["branch", &branch]);
        let mut foreign = current.clone();
        foreign.repo = Dir::new(other.to_str().unwrap());
        foreign.common = None;
        assert!(unheld::apply(&locks, &foreign, Remove).is_err());
        assert_eq!(std::fs::read(&draft).unwrap(), b"later edits");
        assert!(branch_listed(&other, &branch));
        std::fs::remove_dir_all(other).unwrap();
        unheld::apply(&locks, &current, Remove).unwrap();
        assert!(!wt.exists());
        assert!(branch_listed(&repo, &branch));
        std::fs::remove_dir_all(repo).unwrap();
    }

    /// Without leave to discard, a checkout holding uncommitted work —
    /// changed or new files alike — is refused and stays whole; with it, it
    /// goes. A clean one goes either way.
    #[test]
    fn a_planned_removal_without_leave_to_discard_keeps_a_dirty_checkout() {
        let locks = RepoLocks::default();
        for name in ["edited", "added"] {
            let (repo, wt, _branch) = repo_with_worktree(&format!("keep-dirty-{name}"));
            if name == "edited" {
                std::fs::write(wt.join("tracked.txt"), "first").unwrap();
                git(&wt, &["add", "tracked.txt"]);
                git(&wt, &["commit", "-q", "-m", "tracked"]);
                std::fs::write(wt.join("tracked.txt"), "edited").unwrap();
            } else {
                std::fs::write(wt.join("new.txt"), "new").unwrap();
            }
            let refused = remove_planned_checkout(&locks, &repo, &wt, false).expect_err("a dirty checkout is refused");
            assert_eq!(refused, creation::changed());
            assert!(wt.exists(), "{name}: the checkout stays");
            assert!(git_out(&repo, &["worktree", "list", "--porcelain"]).contains(wt.to_string_lossy().as_ref()), "{name}: still registered");
            remove_planned_checkout(&locks, &repo, &wt, true).expect("with leave, it goes");
            assert!(!wt.exists(), "{name}: gone with leave");
            let _ = std::fs::remove_dir_all(&repo);
        }
        let (repo, wt, _branch) = repo_with_worktree("clean-without-leave");
        remove_planned_checkout(&locks, &repo, &wt, false).expect("a clean checkout goes without leave");
        assert!(!wt.exists());
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn branch_discovery_excludes_a_visitor() {
        let (repo, wt, _) = repo_with_worktree("reap-created");
        // The visitor carries a TRUSTED source (explicit HEAD) and sits on the
        // same commit as everything else — so the timestamp separation below
        // is the ONE guard this test isolates.
        git_at(&repo, 1_700_000_000, &["branch", "visitor", "HEAD"]);
        git(&wt, &["switch", "-q", "-c", "kd/side-branch"]);
        git(&wt, &["switch", "-q", "visitor"]);

        let born = born_branches(&RepoLocks::default(), &repo, &wt).expect("read");
        assert!(born.iter().any(|(b, _)| b == "kd/side-branch") && !born.iter().any(|(b, _)| b == "visitor"), "{born:?}");
        remove_planned_checkout(&RepoLocks::default(), &repo, &wt, false).unwrap();
        let visitor = git_out(&repo, &["branch", "--list", "visitor"]);
        assert!(!visitor.trim().is_empty(), "the visiting branch was reaped");
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn a_ticket_resolves_a_branch_name_base_so_provenance_trusts_the_birth() {
        // The "+ Agent" dialog sends the base as a branch NAME. Passed through
        // verbatim it would be recorded as a name-sourced creation — untrusted
        // by provenance — and the born branch would never be attributed back.
        let repo = init_repo("name-base");
        let current = git_out(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
            .trim()
            .to_string();
        let base_sha = keepdeck_git::repo::resolve_commit(&repo, &current).unwrap();
        let target = repo.with_file_name(format!(
            "{}-wt",
            repo.file_name().unwrap().to_string_lossy()
        ));
        let _ = std::fs::remove_dir_all(&target);

        let branch = "kd/ws/1";
        create_by_ticket(&RepoLocks::default(), &repo, &target, branch, Some(&current)).expect("create with a branch-name base");

        // The branch's OWN creation record is what this test is about: a
        // name-sourced one ("branch: Created from main") is refused by
        // provenance's trust rule, a sha-sourced one is accepted.
        //
        // Asserting through `created_branches` instead would drag in the
        // timestamp pairing, which is a different rule and an inherently racy
        // one: `git worktree add -b` writes the branch ref and the worktree's
        // HEAD as two ref updates stamping whole seconds of their own, so a
        // create that straddles a tick fails to pair. That made this test
        // flaky under the parallel suite (3 failures in 10 runs) while saying
        // nothing about the base resolution it is named for. The pairing is
        // unit-tested against hand-built reflogs in `provenance`.
        let source = git_out(&repo, &["log", "-g", "--format=%gs", branch])
            .lines()
            .last()
            .map(|line| {
                line.trim()
                    .strip_prefix("branch: Created from ")
                    .map(str::to_string)
            });
        let metadata = worktree_base::read(&target).expect("read private base metadata");

        // Swept before ANY assertion or unwrap below, so no failure mode
        // leaves the repo and its worktree behind — and so the sweep happens
        // even when the parse, not the rule, is what went wrong.
        let _ = std::fs::remove_dir_all(&target);
        let _ = std::fs::remove_dir_all(&repo);

        let source = source
            .expect("the branch has a creation reflog entry")
            .expect("created, not moved");
        // The same widths `head::is_commit_sha` trusts — SHA-1 and SHA-256.
        // Asserting only 40 would fail a correct build on a sha256 repo and
        // point at "base resolution", which would not be the problem.
        assert!(
            matches!(source.len(), 40 | 64)
                && source.chars().all(|c| c.is_ascii_hexdigit()),
            "base reached git as {source:?}, not a resolved commit sha",
        );
        assert_eq!(
            metadata,
            worktree_base::BaseMetadata {
                branch_ref: Some(format!("refs/heads/{current}")),
                at_creation: Some(base_sha),
                managed_branch_ref: Some(format!("refs/heads/{branch}")),
            }
        );
    }

    #[test]
    fn a_ticket_from_a_branch_keeps_its_identity_after_a_rebase() {
        let repo = init_repo("pinned-base-identity");
        let current = git_out(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
            .trim()
            .to_string();
        let base_sha = keepdeck_git::repo::resolve_commit(&repo, &current).unwrap();
        let target = repo.with_file_name(format!(
            "{}-wt",
            repo.file_name().unwrap().to_string_lossy()
        ));
        let _ = std::fs::remove_dir_all(&target);

        create_by_ticket(&RepoLocks::default(), &repo, &target, "kd/batch/1", Some(&current)).expect("create from a branch base");
        let agent = target.clone();

        std::fs::write(agent.join("agent.txt"), "agent\n").unwrap();
        git(&agent, &["add", "."]);
        git(&agent, &["commit", "-q", "-m", "agent work"]);
        std::fs::write(repo.join("main.txt"), "main\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "main moves"]);
        let new_main = keepdeck_git::repo::resolve_commit(&repo, &current).unwrap();
        git(&agent, &["rebase", "-q", &current]);

        let metadata = worktree_base::read(&agent).expect("read metadata");
        let fork = metadata
            .fork_point(&agent, "HEAD")
            .expect("resolve dynamic fork");
        assert_eq!(metadata.branch_ref, Some(format!("refs/heads/{current}")));
        assert_eq!(metadata.at_creation, Some(base_sha));
        assert_eq!(
            metadata.managed_branch_ref,
            Some("refs/heads/kd/batch/1".to_string())
        );
        assert_eq!(fork, Some(new_main));

        let _ = std::fs::remove_dir_all(&target);
        let _ = std::fs::remove_dir_all(&repo);
    }

    pub(super) fn install_post_checkout(repo: &Path, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let hooks = repo.join(".git/test-hooks");
        std::fs::create_dir(&hooks).unwrap();
        let hook = hooks.join("post-checkout");
        std::fs::write(&hook, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        git(repo, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
    }

    fn assert_checkout_kept(repo: &Path, target: &Path, tip: &str) {
        assert_eq!(std::fs::read(target.join("unsaved")).unwrap(), b"keep\n");
        assert_eq!(repo::resolve_commit(repo, "refs/heads/kd/new").unwrap(), tip);
        let rows = worktree::list(repo).unwrap();
        assert!(rows.iter().any(|row| worktree::paths_match(&row.path, target) && row.branch.as_deref() == Some("kd/new")));
    }

    #[test]
    fn a_failed_post_checkout_leaves_the_ticket_uncertain_and_the_checkout_intact() {
        let repo = init_repo("failed-post-checkout");
        let base = repo::resolve_commit(&repo, "HEAD").unwrap();
        install_post_checkout(&repo, "echo keep > unsaved\nexit 1");
        let output = tempfile::tempdir().unwrap();
        let target = output.path().join("checkout");
        let result = create_by_ticket(&RepoLocks::default(), &repo, &target, "kd/new", None);
        assert!(matches!(result, Err(CreateError::Uncertain { issue: CreationIssue::Add, .. })), "{result:?}");
        assert_checkout_kept(&repo, &target, &base);
        std::fs::remove_dir_all(repo).unwrap();
    }

    #[test]
    fn metadata_failure_keeps_the_checkout_and_a_branch_changed_during_add() {
        let repo = init_repo("metadata-failure");
        check_metadata_failure(&repo);
    }

    #[test]
    fn metadata_failure_preserves_a_sha256_checkout() {
        let Some(repo) = init_sha256_repo("metadata-failure-sha256") else { return };
        assert_eq!(keepdeck_git::repo::resolve_commit(&repo, "HEAD").unwrap().len(), 64);
        check_metadata_failure(&repo);
    }

    fn check_metadata_failure(repo: &Path) {
        // A successful add can run a hook before metadata is written. Its
        // changes and a replacement branch tip must survive a later error.
        let original = keepdeck_git::repo::resolve_commit(repo, "HEAD").unwrap();
        git(repo, &["commit", "--allow-empty", "-qm", "base"]);
        let base = keepdeck_git::repo::resolve_commit(repo, "HEAD").unwrap();
        install_post_checkout(repo, "echo keep > unsaved\ngit update-ref refs/heads/kd/new HEAD~1");
        let output = tempfile::tempdir().unwrap();
        let target = output.path().join("checkout");
        let result = add_worktree_with_base(repo, &target, "kd/new", &base, Some("refs/heads/invalid branch"));
        assert!(matches!(result, Err(CreateError::Uncertain { issue: CreationIssue::Metadata, .. })));
        assert_checkout_kept(repo, &target, &original);
        std::fs::remove_dir_all(repo).unwrap();
    }

    #[test]
    fn the_born_branches_of_an_externally_deleted_worktree_are_still_read() {
        // The dir vanished behind KeepDeck's back, but the admin record still
        // holds the provenance until prune — the plan's read survives the same
        // external deletion the checkout step falls through.
        let repo = init_repo("reap-gone");
        let branch = "kd/reap-gone/1".to_string();
        let wt = repo.with_file_name(format!("{}-wt", repo.file_name().unwrap().to_string_lossy()));
        let _ = std::fs::remove_dir_all(&wt);
        git_at(&repo, 1_700_000_000, &["worktree", "add", "-q", "-b", &branch, wt.to_str().unwrap()]);
        git_at(&wt, 1_700_000_100, &["switch", "-q", "-c", "kd/side-branch"]);
        git_at(&wt, 1_700_000_200, &["switch", "-q", &branch]);
        std::fs::remove_dir_all(&wt).unwrap();

        let born = born_branches(&RepoLocks::default(), &repo, &wt).expect("read from the admin record");
        assert!(born.iter().any(|(b, _)| b == "kd/side-branch"), "{born:?}");
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn lists_every_checkout_with_its_changed_entries() {
        let (repo, wt, branch) = repo_with_worktree("list-changed");
        std::fs::write(wt.join("wip.txt"), "uncommitted").unwrap();
        std::fs::create_dir_all(wt.join("new/dir")).unwrap();
        std::fs::write(wt.join("new/dir/a.txt"), "a").unwrap();
        // A plain status would record the new time of an unchanged file.
        let touched = std::fs::File::options().write(true).open(repo.join("README.md")).unwrap();
        touched.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1)).unwrap();
        let index = std::fs::read(repo.join(".git/index")).unwrap();

        let rows = list_worktrees(&repo, None, &RepoLocks::default(), || Some(Protection::default())).expect("listed");

        assert!(std::fs::read(repo.join(".git/index")).unwrap() == index, "a listing leaves the index alone");
        assert_eq!(rows.len(), 2, "the main checkout and the linked one");
        let linked = rows.iter().find(|row| row.branch.as_deref() == Some(branch.as_str())).expect("the linked row");
        // A file and an untracked directory: two entries, as git counts them.
        assert_eq!(linked.changed, Some(2));
        assert!(!linked.prunable && !linked.detached);
        let main = rows.iter().find(|row| row.branch.as_deref() != Some(branch.as_str())).expect("the main row");
        assert_eq!(main.changed, Some(0));
        let _ = std::fs::remove_dir_all(&wt);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn a_checkout_whose_folder_is_gone_is_prunable_and_its_changes_unknown() {
        let (repo, wt, branch) = repo_with_worktree("list-gone");
        std::fs::remove_dir_all(&wt).unwrap();

        let rows = list_worktrees(&repo, Some(true), &RepoLocks::default(), || Some(Protection::default())).expect("listed");

        let gone = rows.iter().find(|row| row.branch.as_deref() == Some(branch.as_str())).expect("the gone row");
        assert!(gone.prunable);
        assert_eq!(gone.changed, None, "unknown, never a silent 0");
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn worktree_list_distinguishes_plain_folders_from_unavailable_sources() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().canonicalize().unwrap();
        let primary = project_repo(&folder, "primary");
        let secondary = project_repo(&folder, "secondary");
        let linked = folder.join("linked");
        let other_linked = folder.join("other-linked");
        let detached = folder.join("detached");
        git(&primary, &["branch", "-m", "trunk"]);
        git(&primary, &["worktree", "add", "-qb", "review", linked.to_str().unwrap()]);
        git(&secondary, &["worktree", "add", "-qb", "review", other_linked.to_str().unwrap()]);
        git(&primary, &["worktree", "add", "-q", "--detach", detached.to_str().unwrap(), "HEAD"]);
        let alias = folder.join("alias");
        std::os::unix::fs::symlink(&linked, &alias).unwrap();

        let notes = folder.join("notes");
        std::fs::create_dir(&notes).unwrap();
        std::fs::write(notes.join("notes.txt"), "some notes").unwrap();
        let damaged = folder.join("damaged");
        std::fs::create_dir(&damaged).unwrap();
        std::fs::write(damaged.join(".git"), "gitdir: missing").unwrap();

        let locks = RepoLocks::default();
        let list = |path: &Path, linked_only| list_worktrees(path, linked_only, &locks, || Some(Protection::default()));
        for mode in [None, Some(true)] {
            assert!(list(&notes, mode).expect("plain folder").is_empty());
            assert!(list(&folder.join("missing"), mode).is_err());
            assert!(list(&damaged, mode).is_err());
        }

        let full = list(&primary, None).expect("full primary listing");
        assert_eq!(full.len(), 3);
        assert!(full.iter().any(|row| Path::new(&row.path) == primary && row.branch.as_deref() == Some("trunk")));
        assert_eq!(full, list(&primary, Some(false)).unwrap());
        let linked_rows = list(&primary, Some(true)).expect("linked primary listing");
        assert_eq!(linked_rows.len(), 2);
        for row in &linked_rows {
            assert!(full.contains(row), "preserve all data, including selection");
        }
        assert!(linked_rows.iter().any(|row| Path::new(&row.path) == linked && row.branch.as_deref() == Some("review")));
        assert!(linked_rows.iter().any(|row| Path::new(&row.path) == detached && row.detached));
        for source in [&linked, &alias] {
            let rows = list(source, Some(true)).expect("list from a linked source");
            assert_eq!(
                rows.iter().map(|row| &row.path).collect::<Vec<_>>(),
                linked_rows.iter().map(|row| &row.path).collect::<Vec<_>>()
            );
        }

        let other = list(&secondary, Some(true)).expect("linked secondary listing");
        let [row] = other.as_slice() else {
            panic!("expected one linked checkout: {other:?}");
        };
        assert_eq!(Path::new(&row.path), other_linked);
        assert_eq!(row.branch.as_deref(), Some("review"));
        assert!(row.selection.is_some());
        // Another worktree at the same path, on the same branch and commit.
        // Open directories keep their inodes from being given to it.
        let admin = secondary.join(".git/worktrees/other-linked");
        let _kept = [&other_linked, &admin].map(|dir| std::fs::File::open(dir).unwrap());
        git(&secondary, &["worktree", "remove", other_linked.to_str().unwrap()]);
        git(&secondary, &["worktree", "add", "-q", other_linked.to_str().unwrap(), "review"]);
        let again = list(&secondary, Some(true)).unwrap();
        assert_eq!((&again[0].path, &again[0].branch, &again[0].head), (&row.path, &row.branch, &row.head));
        assert!(row.registration.is_some() && again[0].registration.is_some());
        assert_ne!(again[0].registration, row.registration);
        let without_protection = list_worktrees(&primary, Some(true), &locks, || None).unwrap();
        assert_eq!(without_protection.len(), 2);
        assert!(without_protection.iter().any(|row| row.detached && row.selection.is_none()));
        // A folder deleted by hand takes only its own worktree out of use.
        std::fs::remove_dir_all(&detached).unwrap();
        let rows = list(&primary, Some(true)).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.registration.is_some() != row.prunable));
    }

    #[test]
    fn worktree_list_keeps_both_linked_checkouts_of_a_bare_repository() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().canonicalize().unwrap();
        let primary = project_repo(&folder, "primary");
        let bare = folder.join("bare.git");
        git(&primary, &["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
        let first = folder.join("first");
        let second = folder.join("second");
        git(&bare, &["worktree", "add", "-qb", "first", first.to_str().unwrap(), "HEAD"]);
        git(&bare, &["worktree", "add", "-qb", "second", second.to_str().unwrap(), "HEAD"]);

        let locks = RepoLocks::default();
        let list = |mode| list_worktrees(&second, mode, &locks, || Some(Protection::default())).unwrap();
        let full = list(None);
        assert_eq!(full.len(), 2);
        assert!(full.iter().any(|row| Path::new(&row.path) == first));
        assert!(full.iter().any(|row| Path::new(&row.path) == second));
        assert_eq!(list(Some(true)), full);
    }

    #[test]
    fn keeps_a_checkouts_commit_as_a_tag_and_never_moves_one_already_there() {
        let (repo, wt, _branch) = repo_with_worktree("save-head");
        std::fs::write(wt.join("f.txt"), "work").unwrap();
        git(&wt, &["add", "."]);
        git(&wt, &["commit", "-q", "-m", "only here"]);
        git(&wt, &["checkout", "-q", "--detach"]);
        let tip = git_out(&wt, &["rev-parse", "HEAD"]).trim().to_string();

        let locks = RepoLocks::default();
        let mut target = selected(&repo, &wt, false);
        assert!(unheld::apply(&locks, &target, Remove).is_err());
        target.tag = Some("archive/test/save-head".into());
        unheld::apply(&locks, &target, Tag).expect("saved");
        assert_eq!(git_out(&repo, &["rev-parse", "archive/test/save-head"]).trim(), tip);

        // Taken: refused, and the tag stays where it was.
        git(&wt, &["commit", "-q", "--allow-empty", "-m", "moved on"]);
        assert!(unheld::apply(&locks, &target, Remove).is_err());
        target.selection = selected(&repo, &wt, false).selection;
        assert!(unheld::apply(&locks, &target, Tag).is_err());
        assert!(unheld::apply(&locks, &target, Remove).is_err());
        assert_eq!(git_out(&repo, &["rev-parse", "archive/test/save-head"]).trim(), tip);
        target.tag = Some("archive/test/second".into());
        unheld::apply(&locks, &target, Tag).unwrap();
        git(&repo, &["tag", "-d", "archive/test/second"]);
        assert!(unheld::apply(&locks, &target, Remove).is_err());
        unheld::apply(&locks, &target, Tag).unwrap();
        unheld::apply(&locks, &target, Remove).unwrap();
        assert!(!wt.exists());
        let _ = std::fs::remove_dir_all(&repo);
    }

    /// A worktree whose subdirectory git cannot unlink: the removal fails for
    /// real, and git drops the administrative record anyway. The returned guard
    /// owns BOTH temp directories and restores the permission on any exit, so a
    /// failing assertion — or an early return on a machine where the permission
    /// does not bite — cannot leak a directory `rm -rf` is unable to clear.
    #[cfg(unix)]
    fn repo_with_undeletable_worktree(label: &str) -> (PathBuf, Unlockable, String) {
        use std::os::unix::fs::PermissionsExt;
        let repo = init_repo(label);
        // COMMITTED, not just present: an untracked file would trip our own
        // dirty check before a non-force removal ever reached git, and it is
        // git's unlink that has to be the thing that fails here.
        std::fs::create_dir_all(repo.join("locked")).unwrap();
        std::fs::write(repo.join("locked").join("f"), "x").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "locked"]);

        let branch = format!("kd/{label}/1");
        let wt = repo.with_file_name(format!(
            "{}-wt",
            repo.file_name().unwrap().to_string_lossy()
        ));
        let _ = std::fs::remove_dir_all(&wt);
        git(&repo, &["worktree", "add", "-q", "-b", &branch, wt.to_str().unwrap()]);
        std::fs::set_permissions(wt.join("locked"), std::fs::Permissions::from_mode(0o555))
            .unwrap();
        (
            repo.clone(),
            Unlockable {
                wt,
                repo: repo.clone(),
            },
            branch,
        )
    }

    /// Restores the 0o555 fixture on the way out, panic or not — the permission
    /// is what makes the leftover undeletable, so leaking it poisons the temp
    /// dir for every later run that draws the same pid.
    #[cfg(unix)]
    struct Unlockable {
        wt: PathBuf,
        repo: PathBuf,
    }

    #[cfg(unix)]
    impl Drop for Unlockable {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(
                self.wt.join("locked"),
                std::fs::Permissions::from_mode(0o755),
            );
            let _ = std::fs::remove_dir_all(&self.wt);
            // The repo too: a test that bails out early (running as root) would
            // otherwise leave it, and the next run drawing the same pid trips
            // over the leftover with a message about git.
            let _ = std::fs::remove_dir_all(&self.repo);
        }
    }

    /// Does the 0o555 fixture actually stop a write? It does not for root, and a
    /// test that leans on the permission would then assert the opposite of what
    /// happens. Probing the property beats probing the uid: it is the property
    /// the fixture needs.
    #[cfg(unix)]
    fn write_is_blocked(dir: &Path) -> bool {
        let probe = dir.join("probe");
        match std::fs::write(&probe, "x") {
            Ok(()) => {
                let _ = std::fs::remove_file(&probe);
                false
            }
            Err(_) => true,
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_partial_git_removal_leaves_the_residual_folder_and_branch_alone() {
        // Git deletes the administrative record even when the directory delete
        // fails. The failure reaches lifecycle while the
        // registration is gone and the branch stays. An unwritable subdirectory makes git's
        // recursive delete fail for real, without depending on the timing that
        // produced it in the wild (staged-skills arming re-creating `.agents`
        // mid-delete).
        let (repo, wt, branch) = repo_with_undeletable_worktree("husk");
        if !write_is_blocked(&wt.wt.join("locked")) {
            return; // running as root: git would not fail, so there is no husk
        }
        let locks = RepoLocks::default();

        remove_planned_checkout(&locks, &repo, &wt.wt, true).expect_err("the partial removal is reported");
        assert!(wt.wt.join("locked/f").exists());
        let list = git_out(&repo, &["worktree", "list", "--porcelain"]);
        assert!(!list.contains("-wt"), "registration leaked:\n{list}");
        assert!(branch_listed(&repo, &branch));
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn remove_keeps_a_directory_whose_git_pointer_dangles() {
        // A `.git` pointer whose target is missing is NOT evidence that the
        // directory is ours to delete: a healthy submodule and any worktree
        // under `worktree.useRelativePaths` look exactly like this to a check
        // that resolves the pointer against the process cwd. A removal git
        // refuses must leave the directory alone, whatever its pointer says.
        let repo = init_repo("dangling-pointer");
        let stray = repo.with_file_name("keepdeck-dangling-dir");
        let _ = std::fs::remove_dir_all(&stray);
        std::fs::create_dir_all(&stray).unwrap();
        std::fs::write(stray.join("work.txt"), "mine").unwrap();
        std::fs::write(stray.join(".git"), "gitdir: /nowhere/.git/worktrees/x").unwrap();

        let result = remove_planned_checkout(&RepoLocks::default(), &repo, &stray, true);

        assert!(result.is_err(), "git refused, so nothing may be deleted");
        assert!(stray.join("work.txt").exists(), "work was destroyed");
        let _ = std::fs::remove_dir_all(&stray);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn remove_keeps_a_live_submodule_aimed_at_by_a_forced_removal() {
        // The shape that made this a data-loss bug: git writes a submodule's
        // `.git` pointer RELATIVE to the file's own directory, so a check that
        // resolved it against the process cwd read a perfectly healthy submodule
        // as an abandoned leftover — and `git worktree remove` fails on it,
        // which was that check's precondition for deleting.
        let repo = init_repo("submodule-host");
        let lib = repo.with_file_name("keepdeck-submodule-lib");
        let _ = std::fs::remove_dir_all(&lib);
        std::fs::create_dir_all(&lib).unwrap();
        git(&lib, &["init", "-q"]);
        configure_repo(&lib);
        let added = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["-c", "protocol.file.allow=always", "submodule", "add", "-q"])
            .arg(&lib)
            .arg("vendor/sub")
            .status()
            .expect("run git");
        if !added.success() {
            let _ = std::fs::remove_dir_all(&lib);
            let _ = std::fs::remove_dir_all(&repo);
            return; // this git refuses local submodules outright; nothing to prove
        }
        let sub = repo.join("vendor").join("sub");
        std::fs::write(sub.join("mywork.txt"), "uncommitted").unwrap();
        let pointer = std::fs::read_to_string(sub.join(".git")).unwrap();
        assert!(pointer.contains("../"), "expected a relative pointer: {pointer}");

        let result = remove_planned_checkout(&RepoLocks::default(), &repo, &sub, true);

        assert!(result.is_err(), "a submodule is not a worktree to remove");
        assert!(sub.join("mywork.txt").exists(), "the submodule was destroyed");
        let _ = std::fs::remove_dir_all(&lib);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn remove_refuses_a_directory_that_is_not_a_worktree() {
        // A plain directory a plan named: git refuses, and nothing else may
        // decide to delete it.
        let repo = init_repo("not-a-husk");
        let stray = repo.with_file_name("keepdeck-stray-dir");
        let _ = std::fs::remove_dir_all(&stray);
        std::fs::create_dir_all(&stray).unwrap();
        std::fs::write(stray.join("work.txt"), "mine").unwrap();

        let result = remove_planned_checkout(&RepoLocks::default(), &repo, &stray, true);

        assert!(result.is_err(), "a stray directory must not be removed");
        assert!(stray.join("work.txt").exists(), "work was destroyed");
        let _ = std::fs::remove_dir_all(&stray);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn remove_keeps_the_worktree_when_git_refuses_outright() {
        // The other side of the husk rule: a git that refuses BEFORE touching
        // anything (here, a locked worktree — that needs `--force` twice)
        // leaves it whole. Deleting the directory ourselves would destroy a
        // worktree git deliberately spared, and its branch, still checked
        // out there, is kept by its own step.
        let (repo, wt, branch) = repo_with_worktree("refused");
        git(&repo, &["worktree", "lock", wt.to_str().unwrap()]);
        let locks = RepoLocks::default();

        let result = remove_planned_checkout(&locks, &repo, &wt, true);
        assert!(result.is_err(), "a refused removal must surface");
        assert!(wt.join(".git").exists(), "the worktree was destroyed");
        let list = git_out(&repo, &["worktree", "list", "--porcelain"]);
        assert!(list.contains("-wt"), "registration was dropped:\n{list}");
        let branches = git_out(&repo, &["branch", "--list", &branch]);
        assert!(!branches.trim().is_empty(), "branch was reaped: {branches}");

        git(&repo, &["worktree", "unlock", wt.to_str().unwrap()]);
        let _ = std::fs::remove_dir_all(&wt);
        let _ = std::fs::remove_dir_all(&repo);
    }

    // ── The lifecycle machine's git doors ───────────────────────────────

    fn branch_listed(repo: &Path, name: &str) -> bool {
        !git_out(repo, &["branch", "--list", name]).trim().is_empty()
    }

    #[test]
    fn a_place_is_free_only_with_no_folder_content_and_no_branch_of_its_name() {
        let repo = init_repo("door-probe");
        let place = repo.with_file_name(format!("{}-place", repo.file_name().unwrap().to_string_lossy()));
        let _ = std::fs::remove_dir_all(&place);
        assert!(!place_taken(&repo, &place, "kd/probe/1"), "nothing there");
        std::fs::create_dir_all(&place).unwrap();
        assert!(!place_taken(&repo, &place, "kd/probe/1"), "an empty folder takes a worktree");
        std::fs::write(place.join("x"), "x").unwrap();
        assert!(place_taken(&repo, &place, "kd/probe/1"), "a folder with something in it");
        std::fs::remove_dir_all(&place).unwrap();
        git(&repo, &["branch", "kd/probe/1"]);
        assert!(place_taken(&repo, &place, "kd/probe/1"), "a branch of the name");
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn ticket_checks_the_original_base_and_only_its_checkout_objects_before_mkdir() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path();
        git(repo, &["init", "-qb", "main"]);
        configure_repo(repo);
        let initial = repo::resolve_commit(repo, "HEAD").unwrap();
        for value in ["parent", "tip"] {
            std::fs::write(repo.join("README.md"), value).unwrap();
            git(repo, &["commit", "-qam", value]);
        }
        let parent = repo::resolve_commit(repo, "HEAD~1").unwrap();
        let tip = repo::resolve_commit(repo, "HEAD").unwrap();
        git(repo, &["tag", "-am", "pinned", "pinned", &tip]);
        git(repo, &["tag", "-am", "old", "old", &initial]);
        git(repo, &["replace", &tip, &initial]);
        let locks = RepoLocks::default();
        let output = tempfile::tempdir().unwrap();
        let destination = output.path().join("new/checkout");
        let branch = "kd/base/1";
        let create = |rev| create_by_ticket(&locks, repo, &destination, branch, Some(rev));
        let refused = |rev| {
            assert_eq!(create(rev).unwrap_err(), CreateError::Refused("git_base_replaced".into()));
            assert!(!destination.parent().unwrap().exists());
            assert!(!repo::branch_exists(repo, branch).unwrap());
        };
        refused("refs/tags/pinned");
        // The replaced tip has no parent. The original HEAD~1 is local
        // and unaffected, so it remains a valid choice.
        let other = output.path().join("parent");
        create_by_ticket(&locks, repo, &other, "kd/base/2", Some("HEAD~1")).unwrap();
        assert_eq!(repo::resolve_commit(&other, "HEAD").unwrap(), parent);
        assert_eq!(std::fs::read(other.join("README.md")).unwrap(), b"parent");
        git(repo, &["replace", "-d", &tip]);
        for suffix in ["^{tree}", ":README.md"] {
            let selected = git_out(repo, &["rev-parse", &format!("{tip}{suffix}")]);
            let replacement = git_out(repo, &["rev-parse", &format!("{initial}{suffix}")]);
            git(repo, &["replace", selected.trim(), replacement.trim()]);
            refused("refs/tags/pinned");
            git(repo, &["replace", "-d", selected.trim()]);
        }
        // Replacing a tag alone cannot affect materialization of its
        // already resolved original commit.
        git(repo, &["replace", "refs/tags/pinned", "refs/tags/old"]);
        create("refs/tags/pinned").unwrap();
        let metadata = worktree_base::read(&destination).unwrap();
        assert_eq!(metadata.at_creation, Some(tip));
        assert_eq!(metadata.branch_ref, None);
        assert_eq!(
            std::fs::read(destination.join("README.md")).unwrap(),
            b"tip"
        );
        git(repo, &["tag", "-d", "pinned"]);
        assert!(matches!(create("refs/tags/pinned"), Err(CreateError::Refused(_))));
    }

    #[test]
    fn promised_blob_is_not_fetched_or_published_by_a_ticket() {
        let source = tempfile::tempdir().unwrap();
        let root = source.path();
        git(root, &["init", "-qb", "main"]);
        configure_repo(root);
        git(root, &["config", "uploadpack.allowFilter", "true"]);
        let target = tempfile::tempdir().unwrap();
        git(
            target.path(),
            &[
                "clone",
                "-q",
                "--no-local",
                "--no-checkout",
                "--filter=blob:none",
                root.to_str().unwrap(),
                "clone",
            ],
        );
        let repo = target.path().join("clone");
        let missing = || git_out(&repo, &["rev-list", "--objects", "--missing=print", "HEAD"]);
        let before = missing();
        assert!(before.lines().any(|entry| entry.starts_with('?')));
        let path = target.path().join("new/checkout");
        let branch = "kd/missing/1";
        let result = create_by_ticket(&RepoLocks::default(), &repo, &path, branch, None);
        assert_eq!(result.unwrap_err(), CreateError::Refused("git_base_unavailable".into()));
        assert_eq!(missing(), before);
        assert!(!path.parent().unwrap().exists());
        assert!(!repo::branch_exists(&repo, branch).unwrap());
        assert_eq!(worktree::list(&repo).unwrap().len(), 1);
    }

    #[test]
    fn ticket_reservations_follow_aliases_and_registered_checkout_roots_in_both_directions() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path();
        git(folder, &["init", "-q", "repo"]);
        let repo = folder.join("repo");
        configure_repo(&repo);
        let real = folder.join("base");
        std::fs::create_dir(&real).unwrap();
        let alias = folder.join("alias");
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let locks = RepoLocks::default();
        let at = alias.join("wt");
        let ticket = plan(&repo, &at, "review", None).unwrap();
        let path = |p: &Path| Dir::new(p.to_str().unwrap());
        for held in [real.clone(), real.join("wt"), real.join("wt/session")] {
            let protected = Protection { paths: vec![path(&held)], ..Default::default() };
            assert!(matches!(creation::create(&locks, &ticket, &protected), Err(CreateError::Refused(_))), "{held:?}");
        }
        let base = Protection { bases: vec![path(&real.join("wt/base"))], ..Default::default() };
        assert!(matches!(creation::create(&locks, &ticket, &base), Err(CreateError::Refused(_))));
        assert!(!at.exists());
        git(folder, &["init", "-q", "other"]);
        let other = folder.join("other");
        configure_repo(&other);
        git(&other, &["worktree", "add", "-qb", "review", real.to_str().unwrap()]);
        let lock = other.join(".git/worktrees/base/index.lock");
        std::fs::write(&lock, "busy").unwrap();
        let projects = Protection { repositories: vec![path(&other)], ..Default::default() };
        assert!(matches!(creation::create(&locks, &ticket, &projects), Err(CreateError::Refused(_))));
        assert!(!at.exists());
        assert!(!repo::branch_exists(&repo, "review").unwrap());

        let outside = folder.join("outside");
        let same_name = plan(&repo, &outside, "review", None).unwrap();
        let base = repo::resolve_commit(&repo, "HEAD").unwrap();
        git(&repo, &["commit", "--allow-empty", "-qm", "move source"]);
        let birth = creation::create(&locks, &same_name, &projects).unwrap();
        assert_eq!(repo::resolve_commit(&outside, "HEAD").unwrap(), base);
        assert!(birth.made_directory);
        assert_eq!(std::fs::read(lock).unwrap(), b"busy");
        assert!(repo::branch_exists(&other, "review").unwrap());
        assert!(matches!(plan(&outside, &folder.join("second"), "review", None), Err(CreateError::Refused(_))));
    }

    pub(super) fn project_repo(folder: &Path, name: &str) -> PathBuf {
        git(folder, &["-c", "init.defaultRefFormat=files", "init", "-qb", "main", name]);
        let repo = folder.join(name);
        configure_repo(&repo);
        repo
    }

    fn bisect_history(repo: &Path, link: &Path) {
        git(repo, &["worktree", "add", "-qb", "neighbor", link.to_str().unwrap()]);
        for message in ["second", "third"] {
            git(link, &["commit", "--allow-empty", "-qm", message]);
        }
    }

    #[test]
    fn ticket_creates_outside_a_bisect_but_requires_a_complete_inventory() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path();
        let repo = project_repo(folder, "repo");
        let other = project_repo(folder, "other");
        let parent = folder.join("parent");
        std::fs::create_dir(&parent).unwrap();
        let alias = folder.join("alias");
        std::os::unix::fs::symlink(&parent, &alias).unwrap();
        let enclosing = plan(&repo, &alias, "independent", None).unwrap();
        let link = parent.join("link");
        bisect_history(&other, &link);
        git(&link, &["bisect", "start", "HEAD", "HEAD~2"]);
        let head = repo::resolve_commit(&link, "HEAD").unwrap();
        let listing = git_out(&other, &["worktree", "list", "--porcelain"]);
        let marker = other.join(".git/worktrees/link/BISECT_START");
        let state = std::fs::read(&marker).unwrap();
        std::fs::write(link.join("unsaved"), "keep").unwrap();
        let locks = RepoLocks::default();
        let projects = Protection {
            repositories: vec![Dir::new(other.to_str().unwrap())],
            ..Default::default()
        };
        let at = folder.join("outside");
        let ticket = plan(&repo, &at, "independent", None).unwrap();
        let broken = other.join(".git/worktrees/broken");
        std::fs::create_dir(&broken).unwrap();
        assert!(matches!(creation::create(&locks, &ticket, &projects), Err(CreateError::Refused(_))));
        std::fs::remove_dir(&broken).unwrap();
        let moved = folder.join("moved");
        std::fs::rename(&link, &moved).unwrap();
        assert!(matches!(creation::create(&locks, &ticket, &projects), Err(CreateError::Refused(_))));
        std::fs::rename(&moved, &link).unwrap();
        assert!(!at.exists() && !repo::branch_exists(&repo, "independent").unwrap());
        assert!(matches!(creation::create(&locks, &enclosing, &projects), Err(CreateError::Refused(_))));
        let inside = plan(&repo, &alias.join("link/inside"), "independent", None).unwrap();
        assert!(matches!(creation::create(&locks, &inside, &projects), Err(CreateError::Refused(_))));
        assert!(!link.join("inside").exists());
        creation::create(&locks, &ticket, &projects).unwrap();
        assert_eq!(repo::current_branch(&at).unwrap().as_deref(), Some("independent"));
        assert_eq!(repo::resolve_commit(&at, "HEAD").unwrap(), repo::resolve_commit(&repo, "HEAD").unwrap());
        assert_eq!(repo::resolve_commit(&link, "HEAD").unwrap(), head);
        assert_eq!(git_out(&other, &["worktree", "list", "--porcelain"]), listing);
        assert_eq!(std::fs::read(marker).unwrap(), state);
        assert_eq!(std::fs::read(link.join("unsaved")).unwrap(), b"keep");
        let busy = plan(&link, &folder.join("from-bisect"), "from-bisect", None).unwrap();
        assert!(matches!(creation::create(&locks, &busy, &projects), Err(CreateError::Refused(_))));
        assert!(!repo::branch_exists(&other, "from-bisect").unwrap());
    }

    #[test]
    fn ticket_accepts_a_checkout_from_a_bare_repository_but_never_the_bare_root() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path();
        let repo = project_repo(folder, "repo");
        git(folder, &["clone", "-q", "--bare", "repo", "bare.git"]);
        let bare = folder.join("bare.git");
        let primary = folder.join("primary");
        git(&bare, &["worktree", "add", "-q", primary.to_str().unwrap(), "main"]);
        let locks = RepoLocks::default();
        let projects = Protection {
            repositories: vec![Dir::new(primary.to_str().unwrap())],
            ..Default::default()
        };
        assert!(plan(&bare, &folder.join("bad"), "unused", None).is_err());
        for (root, name) in [(&primary, "linked"), (&repo, "independent")] {
            let path = folder.join(name);
            let ticket = plan(root, &path, "review", None).unwrap();
            creation::create(&locks, &ticket, &projects).unwrap();
            assert_eq!(repo::current_branch(&path).unwrap().as_deref(), Some("review"));
        }
    }

    #[test]
    fn ticket_confirms_the_new_checkout_when_a_sibling_starts_a_bisect_during_add() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path();
        let repo = project_repo(folder, "repo");
        let link = folder.join("link");
        bisect_history(&repo, &link);
        install_post_checkout(&repo, r#"unset $(git rev-parse --local-env-vars)
git -C ../link -c core.hooksPath=/dev/null bisect start HEAD HEAD~2"#);
        let path = folder.join("new");
        create_by_ticket(&RepoLocks::default(), &repo, &path, "review", None).unwrap();
        assert!(repo.join(".git/worktrees/link/BISECT_START").is_file());
        assert_eq!(repo::current_branch(&path).unwrap().as_deref(), Some("review"));
    }

    #[test]
    fn ticket_rechecks_target_and_other_registrations_after_add() {
        for hook in [
            r#"unset $(git rev-parse --local-env-vars)
git -C ../other worktree add -qb neighbor "$PWD/nested""#,
            "mkdir -p ../other/.git/worktrees/missing",
            r#"touch "$(git rev-parse --git-path index.lock)""#,
            "git update-ref --no-deref HEAD HEAD",
        ] {
            let home = tempfile::tempdir().unwrap();
            let folder = home.path();
            let repo = project_repo(folder, "repo");
            let other = project_repo(folder, "other");
            install_post_checkout(&repo, hook);
            let path = folder.join("new");
            let ticket = plan(&repo, &path, "review", None).unwrap();
            let projects = Protection {
                repositories: vec![Dir::new(other.to_str().unwrap())],
                ..Default::default()
            };
            let result = creation::create(&RepoLocks::default(), &ticket, &projects);
            assert!(matches!(result, Err(CreateError::Uncertain { issue: CreationIssue::Verification, .. })), "{hook}: {result:?}");
            assert!(path.join(".git").is_file() && repo::branch_exists(&repo, "review").unwrap());
        }
    }

    #[test]
    fn ticket_refuses_a_replaced_repository_even_with_the_same_base_commit() {
        let home = tempfile::tempdir().unwrap();
        let repo = home.path().join("repo");
        git(home.path(), &["init", "-q", "repo"]);
        configure_repo(&repo);
        let path = home.path().join("wt");
        let ticket = plan(&repo, &path, "review", None).unwrap();
        std::fs::rename(&repo, home.path().join("old")).unwrap();
        git(home.path(), &["clone", "-q", "old", "repo"]);
        assert!(matches!(creation::create(&RepoLocks::default(), &ticket, &Protection::default()), Err(CreateError::Refused(_))));
        assert!(!path.exists() && !repo::branch_exists(&repo, "review").unwrap());
    }

    #[test]
    fn a_ticket_creates_once_and_never_adopts_an_existing_checkout() {
        let repo = init_repo("door-ticket");
        let locks = RepoLocks::default();
        let wt = repo.with_file_name(format!("{}-wt", repo.file_name().unwrap().to_string_lossy()));
        let _ = std::fs::remove_dir_all(&wt);

        let first = plan(&repo, &wt, "kd/ticket/1", None).unwrap();
        let pending = serde_json::to_vec(&first).unwrap();
        creation::create(&locks, &first, &Protection::default()).expect("created");
        assert_eq!(git_out(&wt, &["branch", "--show-current"]).trim(), "kd/ticket/1");
        // Retry cannot tell a lost result from another checkout at the same
        // path, even on the same branch and base.
        std::fs::write(wt.join("unsaved"), b"keep").unwrap();
        let tip = git_out(&wt, &["rev-parse", "HEAD"]);
        let restored: Ticket = serde_json::from_slice(&pending).unwrap();
        assert!(matches!(creation::create(&RepoLocks::default(), &restored, &Protection::default()), Err(CreateError::Refused(_))));
        assert!(matches!(create_by_ticket(&locks, &repo, &wt, "kd/ticket/1", None), Err(CreateError::Refused(_))));
        assert_eq!(std::fs::read(wt.join("unsaved")).unwrap(), b"keep");
        assert_eq!(git_out(&repo, &["rev-parse", "refs/heads/kd/ticket/1"]), tip);
        // The same place for another branch is someone else's checkout.
        assert!(create_by_ticket(&locks, &repo, &wt, "kd/ticket/2", None).is_err());

        // A taken branch is never stepped over: the ticket names THE branch.
        let other = wt.with_file_name(format!("{}-other", wt.file_name().unwrap().to_string_lossy()));
        let _ = std::fs::remove_dir_all(&other);
        let raced = plan(&repo, &other, "kd/ticket/3", None).unwrap();
        git(&repo, &["branch", "kd/ticket/3"]);
        assert!(matches!(creation::create(&locks, &raced, &Protection::default()), Err(CreateError::Refused(_))));
        assert!(create_by_ticket(&locks, &repo, &other, "kd/ticket/3", None).is_err());
        assert!(!other.join(".git").exists(), "nothing was made");
        assert!(!branch_listed(&repo, "kd/ticket/3-2"), "no stepped name");

        let target = other.join("new");
        std::fs::write(&other, "blocked").unwrap();
        let before = plan(&repo, &target, "kd/retry", None).unwrap();
        assert!(matches!(creation::create(&locks, &before, &Protection::default()), Err(CreateError::Refused(_))));
        assert!(!repo::branch_exists(&repo, "kd/retry").unwrap());
        std::fs::remove_file(&other).unwrap();
        let retry = plan(&repo, &target, "kd/retry", None).unwrap();
        assert_ne!(before.plan.unwrap().attempt, retry.plan.as_ref().unwrap().attempt);
        creation::create(&locks, &retry, &Protection::default()).expect("retry on a free place");
        std::fs::remove_dir_all(&other).unwrap();
        let _ = std::fs::remove_dir_all(&wt);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn the_born_branches_are_read_before_the_checkout_goes_and_a_missing_one_is_an_error() {
        // Each birth at its own committer date: provenance pairs a branch's
        // birth with the checkout's reflog by time, and two births in one
        // second are not told apart.
        let repo = init_repo("door-born");
        let branch = "kd/door-born/1".to_string();
        let wt = repo.with_file_name(format!("{}-wt", repo.file_name().unwrap().to_string_lossy()));
        let _ = std::fs::remove_dir_all(&wt);
        git_at(&repo, 1_700_000_000, &["worktree", "add", "-q", "-b", &branch, wt.to_str().unwrap()]);
        git_at(&wt, 1_700_000_100, &["switch", "-q", "-c", "kd/born-side"]);
        let locks = RepoLocks::default();
        let mut born = born_branches(&locks, &repo, &wt).expect("read");
        born.sort();
        let oid = git_out(&wt, &["rev-parse", "HEAD"]).trim().to_owned();
        assert_eq!(born.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["kd/born-side", &branch]);
        remove_planned_checkout(&locks, &repo, &wt, true).unwrap();
        git(&repo, &["branch", "-D", &branch]);
        git_at(&repo, 1_700_000_000, &["branch", &branch, &oid]);
        let checkout = keepdeck_git::checkout::Checkout::open(&repo).unwrap();
        for (name, observation) in born {
            let removed = keepdeck_git::operation::branch::delete_observed(&checkout, &name, &observation).unwrap();
            assert_eq!(removed, name != branch);
        }
        assert_eq!(git_out(&repo, &["rev-parse", &branch]).trim(), oid);
        assert!(!repo::branch_exists(&repo, "kd/born-side").unwrap());

        let nowhere = repo.with_file_name("keepdeck-door-born-nowhere");
        assert!(born_branches(&locks, &repo, &nowhere).is_err(), "not a checkout");
        let _ = std::fs::remove_dir_all(&wt);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn a_planned_checkout_goes_once_and_a_gone_one_cannot_be_confirmed_again() {
        let (repo, wt, _branch) = repo_with_worktree("door-checkout");
        std::fs::write(wt.join("wip.txt"), "uncommitted").unwrap();
        let locks = RepoLocks::default();
        let target = selected(&repo, &wt, true);
        unheld::apply(&locks, &target, Remove).expect("removed under consent");
        assert!(!wt.exists());
        assert!(is_registered_worktree(&repo, &wt) == Some(false));
        assert!(unheld::apply(&locks, &target, Remove).is_err());
        let _ = std::fs::remove_dir_all(&repo);
    }
}
