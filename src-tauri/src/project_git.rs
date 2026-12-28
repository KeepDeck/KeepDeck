//! Reading PROJECT git state for the plugin `git` capability.
//!
//! The backend `services.git` lands on — the git sibling of [`crate::project_fs`]:
//! one repo's working-tree status ([`project_git_status`]), one path's unified
//! diff ([`project_git_diff_file`]), and a change watch ([`project_git_watch`])
//! so a changes view can follow the repo live instead of polling or asking the
//! user to refresh.
//!
//! Scope containment is [`crate::containment::resolve_within`], exactly like a
//! file read: the `git` capability's scope resolves to the same live roots, and
//! the repo path must sit inside one of them.
//!
//! Reads are pure by construction: the commands that would otherwise refresh
//! the index — status, diff, log, the untracked listing — run under
//! `--no-optional-locks` (see `keepdeck-git`), so a status re-read can never
//! take `index.lock` and stall an agent's own git commands in the same
//! worktree; the ref reads beside them (`rev-parse`, `merge-base`,
//! `for-each-ref`, `symbolic-ref`, `worktree list`) take no such lock to
//! begin with.
//!
//! ## The watch
//!
//! "The repo changed" has several sources, so a watch registers a SET:
//!
//! - the WORKING TREE, recursively — edits anywhere in it change status; on
//!   macOS this is one FSEvents stream per root, the OS walks the tree.
//!   Everything under a `.git` component is dropped here (lockfile churn,
//!   object writes — noise for status);
//! - the repo's private GITDIR, non-recursively — `index` (stage/unstage,
//!   commit), `HEAD` (checkout) and `packed-refs` change state without
//!   touching the working tree. For a linked worktree the gitdir lives
//!   OUTSIDE the working tree (under the main repo's `.git/worktrees/<n>`),
//!   which is exactly why the recursive watcher alone would miss it;
//! - the COMMON gitdir's `refs/`, recursively — branches are SHARED state: a
//!   fetch, reset or merge in another checkout moves a ref without touching
//!   this worktree at all. For linked worktrees the common dir itself is
//!   watched too (packed-refs swaps from gc/pack-refs); the main checkout's
//!   gitdir watcher already covers that file.
//!
//! Delivery is throttled (leading edge, [`MIN_EVENT_GAP`]): a checkout or a
//! build can fire thousands of raw events in a burst, and the webview only
//! needs to learn "something changed" often enough for its own trailing
//! debounce to schedule one fresh status read.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use keepdeck_git::{blob, diff, fork, head, log, repo, status};
use notify::{Event, EventKind, RecommendedWatcher};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::containment::resolve_within;
use crate::project_fs::read::decode_text;
use crate::fswatch;

/// The Tauri event delivering "this repo's git status may have changed" to the
/// webview. Payload is [`ProjectGitChange`]; mirrored by `src/ipc/projectGit.ts`.
pub const PROJECT_GIT_CHANGE_EVENT: &str = "deck://project-git/change";

/// Minimum gap between two deliveries for one watched repo. Trailing-edge
/// correctness lives in the webview's debounce: whatever burst gets swallowed
/// here is picked up by the status read that follows the LAST delivered event.
const MIN_EVENT_GAP: Duration = Duration::from_millis(100);

/// One repo-changed notification. `path` is the repo AS REGISTERED by the
/// webview — its join key, never canonicalized.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGitChange {
    pub path: String,
}

/// The string-only status exposed by the project Git bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub branch: Option<String>,
    pub detached: bool,
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub entries: Vec<GitStatusEntry>,
}

/// One changed path. `staged`/`unstaged` carry the porcelain v2 codes verbatim
/// (`'.'` = unchanged) — interpreting them is presentation logic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatusEntry {
    pub path: String,
    pub orig_path: Option<String>,
    pub staged: char,
    pub unstaged: char,
    pub untracked: bool,
    pub conflicted: bool,
}

impl TryFrom<keepdeck_git::RepoStatus> for GitStatus {
    type Error = String;

    fn try_from(st: keepdeck_git::RepoStatus) -> Result<Self, Self::Error> {
        // Lossy conversion could turn two different files into one action target.
        fn name(raw: Box<[u8]>) -> Result<String, String> {
            String::from_utf8(raw.into_vec()).map_err(|_| "invalid UTF-8 in Git status".to_owned())
        }
        let entries = st
            .entries
            .into_iter()
            .map(|e| {
                Ok(GitStatusEntry {
                    path: name(e.path)?,
                    orig_path: e.orig_path.map(name).transpose()?,
                    staged: e.staged,
                    unstaged: e.unstaged,
                    untracked: matches!(e.kind, status::StatusKind::Untracked),
                    conflicted: matches!(e.kind, status::StatusKind::Unmerged(_)),
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(GitStatus {
            branch: st.branch.map(name).transpose()?,
            detached: st.detached,
            oid: st.oid,
            upstream: st.upstream.map(name).transpose()?,
            ahead: st.ahead,
            behind: st.behind,
            entries,
        })
    }
}

/// Read one repo's working-tree status.
///
/// `(async)` so the git subprocess runs on Tauri's worker pool, never the main
/// IPC thread (the `head_watch`/`project_fs` convention).
#[tauri::command(async)]
pub fn project_git_status(
    path: String,
    roots: Vec<String>,
    everywhere: bool,
) -> Result<GitStatus, String> {
    let repo = resolve_within(&path, &roots, everywhere)?;
    GitStatus::try_from(status::status(&repo).map_err(|e| e.to_string())?)
}

/// What one diff asks for, apart from where the repo is: the file and its
/// two sides. Worktree vs index (default), index vs HEAD (`staged`), or
/// across a revision range when `from` is given (`from..to`, or `from`
/// against the working tree without `to`). `orig_path` is the file's
/// pre-rename path: with it the diff pairs both names instead of reading as
/// a new file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffRequest {
    pub file: String,
    pub staged: bool,
    pub from: Option<String>,
    pub to: Option<String>,
    pub orig_path: Option<String>,
}

/// Unified diff for one tracked path in the repo, as `request` asks for it.
/// Untracked files have no diff (the plugin renders their plain content via
/// `services.fs` instead).
#[tauri::command(async)]
pub fn project_git_diff_file(
    path: String,
    roots: Vec<String>,
    everywhere: bool,
    request: DiffRequest,
) -> Result<GitDiff, String> {
    let repo = resolve_within(&path, &roots, everywhere)?;
    let DiffRequest { file, staged, from, to, orig_path } = request;
    let orig = orig_path.as_deref();
    match from {
        Some(from) => diff::diff_file_range(&repo, &file, &from, to.as_deref(), orig),
        None => diff::diff_file(&repo, &file, staged, orig),
    }
    .map(|capped| GitDiff {
        text: capped.text,
        truncated: capped.truncated,
    })
    .map_err(|e| e.to_string())
}

/// One file as git stores it — at `rev`, or in the index when `rev` is
/// absent: the whole-file side of a diff, which the hunks alone cannot give a
/// reader that needs the lines between them. `None` when the file is not
/// there (added after `rev`, deleted, an unborn HEAD) — and when `rev` names
/// no commit, as a root commit's parent does: the empty side
/// [`project_git_diff_file`]'s range diffs against.
#[tauri::command(async)]
pub fn project_git_file_at(
    path: String,
    roots: Vec<String>,
    everywhere: bool,
    file: String,
    rev: Option<String>,
) -> Result<Option<GitBlob>, String> {
    let repo = resolve_within(&path, &roots, everywhere)?;
    blob::file_at(&repo, &file, rev.as_deref())
        .map(|found| found.map(|stored| GitBlob::new(stored.bytes, stored.truncated)))
        .map_err(|e| e.to_string())
}

/// One stored file as reported to the plugin: its text up to the crate's
/// cap, or none when it is binary — judged on the bytes by the same rule as a
/// working file's read ([`decode_text`]) — and whether it was cut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBlob {
    pub text: Option<String>,
    pub is_binary: bool,
    pub truncated: bool,
}

impl GitBlob {
    fn new(bytes: Vec<u8>, truncated: bool) -> Self {
        let decoded = decode_text(bytes, truncated);
        GitBlob {
            text: decoded.text,
            is_binary: decoded.is_binary,
            truncated,
        }
    }
}

/// One file's diff as reported to the plugin: the text up to the crate's
/// cap, and whether it was cut. Mirrors `keepdeck_git::cmd::Capped`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiff {
    pub text: String,
    pub truncated: bool,
}

/// One commit as reported to the plugin. Mirrors `keepdeck_git::Commit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommit {
    pub sha: String,
    pub author: String,
    pub timestamp: i64,
    pub subject: String,
}

/// A branch's history: the FULL recent log (capped), annotated with its fork
/// point so a UI can draw the boundary between the branch's own commits and
/// the base history beneath them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHistory {
    /// The fork point commit; `None` when there is no meaningful one (the
    /// repo IS on the base branch, no base resolves, or no common ancestor).
    pub fork_sha: Option<String>,
    /// Commits on the branch's own side of the fork — honest even when the
    /// fork sits beyond the listing cap. `None` without a fork.
    pub ahead: Option<u32>,
    /// Recent commits from `HEAD`, newest first, capped — the branch's own
    /// commits first, then the fork commit and the base history below it.
    pub commits: Vec<GitCommit>,
}

/// The default page the webview asks for, and the hard ceiling one read may
/// request — lazy scrolling grows the ask in [`HISTORY_CHUNK`]-sized steps,
/// and even a runaway caller can't flood the webview past the ceiling.
const HISTORY_CHUNK: usize = 50;
const HISTORY_MAX: usize = 10_000;

/// A repo's history for the changes view: the recent log (newest first, up to
/// `limit`, clamped), annotated with the fork point off `base`. Without an
/// explicit base, KeepDeck-managed worktrees use their private Git metadata;
/// legacy/foreign worktrees fall back to the repo's default branch.
#[tauri::command(async)]
pub fn project_git_history(
    path: String,
    roots: Vec<String>,
    everywhere: bool,
    base: Option<String>,
    limit: Option<u32>,
    rev: Option<String>,
) -> Result<GitHistory, String> {
    let repo = resolve_within(&path, &roots, everywhere)?;

    // `rev` lets a caller browse ANY ref's history without a checkout;
    // absent, the walk starts at the working tree's own HEAD. A ref that
    // does not resolve is an error; a HEAD that does not is an UNBORN
    // branch — a repository with no commit yet — and its history is empty,
    // not broken: status works there, and so must the section beside it.
    let tip = match rev.as_deref() {
        Some(rev) => repo::resolve_commit(&repo, rev).map_err(|e| e.to_string())?,
        None => match repo::head_commit(&repo).map_err(|e| e.to_string())? {
            Some(tip) => tip,
            None => {
                return Ok(GitHistory {
                    fork_sha: None,
                    ahead: None,
                    commits: Vec::new(),
                })
            }
        },
    };
    let rev = rev.as_deref().unwrap_or("HEAD");

    // The fork-point ladder — explicit base, then the worktree's own recorded
    // base, then the default branch — lives with the crate (`fork`).
    let fork =
        fork::fork_point(&repo, rev, &tip, base.as_deref()).map_err(|e| e.to_string())?;

    // The FULL recent log — the ref's own commits arrive first (newest-first
    // order), then the fork commit and the base history; the fork sha lets
    // the UI draw the boundary. `ahead` is counted separately so it stays
    // honest whatever window the UI has scrolled to.
    let limit = (limit.unwrap_or(HISTORY_CHUNK as u32) as usize).clamp(1, HISTORY_MAX);
    let commits = log::log(&repo, Some(rev), limit).map_err(|e| e.to_string())?;
    let ahead = match &fork {
        Some(fork) => Some(
            log::count_range(&repo, &format!("{fork}..{rev}")).map_err(|e| e.to_string())?,
        ),
        None => None,
    };

    Ok(GitHistory {
        fork_sha: fork,
        ahead,
        commits: commits
            .into_iter()
            .map(|c| GitCommit {
                sha: c.sha,
                author: c.author,
                timestamp: c.timestamp,
                subject: c.subject,
            })
            .collect(),
    })
}

/// A repo's local branches, for the history browser's ref picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranches {
    /// The branch the working tree is on; `None` when detached.
    pub current: Option<String>,
    /// Local branch names, alphabetical, at most the crate's
    /// `BRANCHES_MAX` of them. Remote-tracking refs are excluded — browsing
    /// history is a LOCAL affair, same rule as the base-branch picker.
    pub branches: Vec<String>,
}

/// List the repo's local branches and which one is checked out.
#[tauri::command(async)]
pub fn project_git_branches(
    path: String,
    roots: Vec<String>,
    everywhere: bool,
) -> Result<GitBranches, String> {
    let repo = resolve_within(&path, &roots, everywhere)?;
    Ok(GitBranches {
        current: repo::current_branch(&repo).map_err(|e| e.to_string())?,
        branches: repo::list_branches(&repo).map_err(|e| e.to_string())?,
    })
}

/// One changed path across a revision range, as reported to the plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitChangedFile {
    pub path: String,
    pub orig_path: Option<String>,
    pub code: char,
}

/// The paths changed across `from..to` (or `from` vs the working tree without
/// `to`) — the file list behind a commit row or the "since fork" summary.
#[tauri::command(async)]
pub fn project_git_changed_files(
    path: String,
    roots: Vec<String>,
    everywhere: bool,
    from: String,
    to: Option<String>,
) -> Result<Vec<GitChangedFile>, String> {
    let repo = resolve_within(&path, &roots, everywhere)?;
    diff::changed_files(&repo, &from, to.as_deref())
        .map(|files| {
            files
                .into_iter()
                .map(|f| GitChangedFile {
                    path: f.path,
                    orig_path: f.orig_path,
                    code: f.code,
                })
                .collect()
        })
        .map_err(|e| e.to_string())
}

/// The live git watchers — one SET per repo (working tree, gitdir, shared
/// refs) in the shared [`fswatch::WatchRegistry`], keyed by the repo path as
/// the webview registered it. Tauri managed state; re-registering a path
/// replaces (and stops) the old set, removing stops it. The key is the
/// registered string verbatim: `/repo` and `/repo/` are two keys here as
/// they are two feeds in the webview, and each change event carries its own
/// key back, which is what makes the join work.
#[derive(Default)]
pub struct ProjectGitWatchers(fswatch::WatchRegistry<Vec<RecommendedWatcher>>);

/// Does a working-tree event matter to git status? Content writes DO (unlike
/// the file tree's structural filter — status is about bytes, not listings);
/// pure access never does; anything under a `.git` component is the
/// gitdir's business, not the working tree's (for the main repo the `.git`
/// dir sits inside the watched root, so the recursive stream reports its
/// lockfile/object churn — all noise for status); and a path git ignores
/// (`skipped`, see [`IgnoredTrees`]) cannot change what status shows.
fn worktree_event_matters(event: &Event, skipped: &dyn Fn(&Path) -> bool) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    event
        .paths
        .iter()
        .any(|p| !p.components().any(|c| c.as_os_str() == ".git") && !skipped(p))
}

/// Which top-level entries of a working tree git ignores — asked once per
/// name, remembered, forgotten when the rules change.
///
/// A build writes thousands of files under `target/` or `node_modules/`;
/// status never looks there, so a watcher that re-read status for each of
/// them paid a git process per burst for nothing. Per TOP-LEVEL name on
/// purpose: the big ignored trees live at the root, and the names there are
/// few — one `check-ignore` each, ever. A nested ignored directory still
/// passes, which costs a spare status read rather than missing one. An
/// ignored directory holding files added by force is not skipped either:
/// those files are tracked, and an edit to them is a status change.
///
/// The memory is emptied whenever the answer could have changed: a
/// `.gitignore` written anywhere in the tree (the rules are what they say
/// now; it passes as an event of its own), and any index or ref move the
/// gitdir watcher reports — a `git add -f` inside a tree remembered as
/// skipped makes its files tracked. What it cannot see is a rule changed
/// OUTSIDE the tree — `.git/info/exclude`, the global excludes file — until
/// the next of those; a tree un-ignored that way stays skipped until then.
struct IgnoredTrees {
    worktree: PathBuf,
    known: Mutex<HashMap<OsString, bool>>,
}

impl IgnoredTrees {
    fn new(worktree: &Path) -> Self {
        Self {
            // The OS reports events by the REAL path (`/private/var/…` for
            // macOS's `/var/…`); a tree named by any other spelling would
            // match none of them, and skip nothing.
            worktree: std::fs::canonicalize(worktree).unwrap_or_else(|_| worktree.to_path_buf()),
            known: Mutex::new(HashMap::new()),
        }
    }

    /// Whether an event at `path` can be skipped: its top-level entry is
    /// ignored and holds nothing tracked. A path outside the tree, or the
    /// tree itself, is never skipped.
    fn skips(&self, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.worktree) else {
            return false;
        };
        let Some(top) = rel.components().next() else {
            return false;
        };
        if rel.file_name().is_some_and(|name| name == ".gitignore") {
            self.forget();
            return false;
        }
        let top = top.as_os_str();
        if let Some(&skipped) = self.known().get(top) {
            return skipped;
        }
        let name = top.to_string_lossy();
        // A git that cannot answer (the tree gone mid-event) skips nothing:
        // a spare read beats a missed one.
        let skipped = repo::is_ignored(&self.worktree, &name).unwrap_or(false)
            && !repo::has_tracked_files(&self.worktree, &name).unwrap_or(true);
        self.known().insert(top.to_owned(), skipped);
        skipped
    }

    /// Drop everything remembered: the next event under each name asks git
    /// again.
    fn forget(&self) {
        self.known().clear();
    }

    fn known(&self) -> std::sync::MutexGuard<'_, HashMap<OsString, bool>> {
        self.known.lock().expect("ignored trees poisoned")
    }
}

/// Does a gitdir event matter to git status? `index` (stage/unstage/commit),
/// `HEAD` (checkout) and anything under `refs` do; lockfiles are the
/// mid-operation swap — the settled rename follows a moment later.
fn gitdir_event_matters(event: &Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    event.paths.iter().any(|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".lock") {
            return false;
        }
        name == "index"
            || name == "HEAD"
            || name == "packed-refs"
            || p.components().any(|c| c.as_os_str() == "refs")
    })
}

/// Does a shared-refs event matter? Anything but pure access and lockfile
/// churn — a loose ref written, moved or deleted at any depth under `refs/`
/// is a branch moving.
fn refs_event_matters(event: &Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    event.paths.iter().any(|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        !name.ends_with(".lock")
    })
}

/// Wire the two watchers for one repo, throttling delivery to one
/// notification per `min_gap`. Split from the command so the pipeline is
/// testable without a Tauri app.
fn spawn_git_watch(
    worktree: &Path,
    gitdir: &Path,
    common_dir: &Path,
    registered: String,
    min_gap: Duration,
    deliver: impl Fn(String) + Send + Sync + 'static,
) -> Result<Vec<RecommendedWatcher>, String> {
    let deliver = Arc::new(deliver);
    // Primed in the past so the first real event always passes the throttle.
    let last_sent = Arc::new(Mutex::new(Instant::now() - min_gap));
    // A plain closure: its captures are Arcs, so it clones per watcher.
    let notify = {
        let deliver = deliver.clone();
        move || {
            let mut last = last_sent.lock().expect("git watch throttle poisoned");
            if last.elapsed() >= min_gap {
                *last = Instant::now();
                deliver(registered.clone());
            }
        }
    };

    let ignored = Arc::new(IgnoredTrees::new(worktree));
    let tree_notify = notify.clone();
    let tree_ignored = ignored.clone();
    let tree_watcher = fswatch::watch_dir_recursive(worktree, move |event| {
        if worktree_event_matters(event, &|path| tree_ignored.skips(path)) {
            tree_notify();
        }
    })?;
    let gitdir_notify = notify.clone();
    let gitdir_watcher = fswatch::watch_dir(gitdir, move |event| {
        if gitdir_event_matters(event) {
            // The index or a ref moved: what was ignored may be tracked now.
            ignored.forget();
            gitdir_notify();
        }
    })?;
    let mut watchers = vec![tree_watcher, gitdir_watcher];

    // SHARED refs live in the COMMON gitdir — a branch moved from another
    // checkout (a fetch, a reset, a merge elsewhere) touches nothing the two
    // watchers above can see. Recursive: loose refs nest (`refs/heads/kd/…`),
    // and the gitdir watcher above is deliberately non-recursive.
    let refs_notify = notify.clone();
    watchers.push(fswatch::watch_dir_recursive(
        &common_dir.join("refs"),
        move |event| {
            if refs_event_matters(event) {
                refs_notify();
            }
        },
    )?);

    // A linked worktree's private gitdir is NOT the common one — watch the
    // common dir too, for the `packed-refs` swaps (gc/pack-refs) that replace
    // loose refs without touching `refs/`. The main checkout's own gitdir
    // watcher already covers this (same directory).
    if common_dir != gitdir {
        let common_notify = notify.clone();
        watchers.push(fswatch::watch_dir(common_dir, move |event| {
            if gitdir_event_matters(event) {
                common_notify();
            }
        })?);
    }
    Ok(watchers)
}

/// Start watching one repo for status-relevant changes, emitting
/// [`PROJECT_GIT_CHANGE_EVENT`]. Scoped exactly like a read. Idempotent per
/// registered path — re-registering replaces the old watcher set.
#[tauri::command(async)]
pub fn project_git_watch<R: tauri::Runtime>(
    app: AppHandle<R>,
    watchers: State<ProjectGitWatchers>,
    path: String,
    roots: Vec<String>,
    everywhere: bool,
) -> Result<(), String> {
    let emitter = app.clone();
    arm_watch(&watchers.0, path, &roots, everywhere, move |registered| {
        let _ = emitter.emit(PROJECT_GIT_CHANGE_EVENT, &ProjectGitChange { path: registered });
    })
}

/// Resolve, wire and register the watcher set for `path` — or, when the
/// path is refused or the repo cannot be read, DROP whatever set the path
/// had. A refusal is an answer about the path as it is now (the worktree
/// gone, the scope narrowed), and a set armed under the old answer kept
/// delivering for a repo the caller was just told it may not watch. Split
/// from the command so the registry's behaviour is testable without a
/// Tauri app.
fn arm_watch(
    registry: &fswatch::WatchRegistry<Vec<RecommendedWatcher>>,
    path: String,
    roots: &[String],
    everywhere: bool,
    deliver: impl Fn(String) + Send + Sync + 'static,
) -> Result<(), String> {
    let armed = resolve_within(&path, roots, everywhere).and_then(|repo| {
        let gitdir = head::git_dir(&repo).map_err(|e| e.to_string())?;
        let common = head::git_common_dir(&repo).map_err(|e| e.to_string())?;
        spawn_git_watch(&repo, &gitdir, &common, path.clone(), MIN_EVENT_GAP, deliver)
    });
    match armed {
        Ok(set) => {
            registry.insert(path, set);
            Ok(())
        }
        Err(reason) => {
            registry.remove(&path);
            Err(reason)
        }
    }
}

/// Stop watching a repo (tab switched away, workspace closed). An unknown path
/// is a no-op.
#[tauri::command]
pub fn project_git_unwatch(watchers: State<ProjectGitWatchers>, path: String) {
    watchers.0.remove(&path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, DataChange, ModifyKind};
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn unique_dir(label: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kd-project-git-{label}-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?} failed in {}", dir.display());
    }

    fn init_repo() -> PathBuf {
        init_repo_with_format("sha1")
    }

    fn init_repo_with_format(format: &str) -> PathBuf {
        let dir = unique_dir("repo");
        git(&dir, &["init", "-q", "-b", "main", &format!("--object-format={format}")]);
        git(&dir, &["config", "user.email", "test@keepdeck.ai"]);
        git(&dir, &["config", "user.name", "KeepDeck Test"]);
        // The machine's global excludes must not reach into the stand.
        git(&dir, &["config", "core.excludesfile", ""]);
        fs::write(dir.join("README.md"), "hello\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        dir
    }

    fn roots(root: &Path) -> Vec<String> {
        vec![root.to_string_lossy().into_owned()]
    }

    // ---- containment ----

    #[test]
    fn status_refuses_a_repo_outside_the_roots() {
        let repo = init_repo();
        let elsewhere = unique_dir("elsewhere");

        let err = project_git_status(
            repo.to_string_lossy().into_owned(),
            roots(&elsewhere),
            false,
        )
        .expect_err("outside the roots must be refused");
        assert!(err.contains("outside"), "unexpected error: {err}");

        fs::remove_dir_all(&repo).ok();
        fs::remove_dir_all(&elsewhere).ok();
    }

    #[test]
    fn file_at_answers_a_stored_side_or_nothing_and_stays_in_the_roots() {
        let repo = init_repo();
        let at = |file: &str, rev: Option<&str>| {
            project_git_file_at(
                repo.to_string_lossy().into_owned(),
                roots(&repo),
                false,
                file.to_string(),
                rev.map(str::to_string),
            )
        };
        assert_eq!(
            at("README.md", Some("HEAD")).unwrap(),
            Some(GitBlob {
                text: Some("hello\n".into()),
                is_binary: false,
                truncated: false
            })
        );
        assert_eq!(at("missing.md", None).unwrap(), None);

        fs::write(repo.join("logo.bin"), b"PNG\0\x01\x02").unwrap();
        git(&repo, &["add", "logo.bin"]);
        assert_eq!(
            at("logo.bin", None).unwrap(),
            Some(GitBlob {
                text: None,
                is_binary: true,
                truncated: false
            })
        );

        // No NUL, but not UTF-8 either: binary, never replacement characters.
        fs::write(repo.join("latin1.txt"), b"caf\xe9\n").unwrap();
        git(&repo, &["add", "latin1.txt"]);
        assert_eq!(
            at("latin1.txt", None).unwrap(),
            Some(GitBlob {
                text: None,
                is_binary: true,
                truncated: false
            })
        );

        let elsewhere = unique_dir("elsewhere");
        let err = project_git_file_at(
            repo.to_string_lossy().into_owned(),
            roots(&elsewhere),
            false,
            "README.md".into(),
            None,
        )
        .expect_err("outside the roots must be refused");
        assert!(err.contains("outside"), "unexpected error: {err}");
        fs::remove_dir_all(&repo).ok();
        fs::remove_dir_all(&elsewhere).ok();
    }

    #[test]
    fn empty_roots_authorize_nothing() {
        let repo = init_repo();
        let err = project_git_status(repo.to_string_lossy().into_owned(), vec![], false)
            .expect_err("empty workspace roots must refuse");
        assert!(err.contains("outside"), "unexpected error: {err}");
        fs::remove_dir_all(&repo).ok();
    }

    // ---- status + diff over IPC-shaped calls ----

    #[test]
    fn status_and_diff_round_trip() {
        let repo = init_repo();
        fs::write(repo.join("README.md"), "changed\n").unwrap();

        let st = project_git_status(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
        )
        .expect("status");
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert_eq!(st.entries.len(), 1);
        assert_eq!(st.entries[0].path, "README.md");
        assert_eq!(st.entries[0].unstaged, 'M');

        let diff = project_git_diff_file(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            DiffRequest {
                file: "README.md".to_string(),
                staged: false,
                from: None,
                to: None,
                orig_path: None,
            },
        )
        .expect("diff");
        assert!(diff.text.contains("-hello"));
        assert!(diff.text.contains("+changed"));
        assert!(!diff.truncated);

        fs::remove_dir_all(&repo).ok();
    }

    // ---- history over IPC-shaped calls ----

    /// Give the repo a fake `origin/main` at the CURRENT head so
    /// `default_branch` resolves (the fork-point default) without a network.
    fn fake_origin_main_here(repo: &Path) {
        git(repo, &["config", "remote.origin.url", "."]);
        git(
            repo,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/*:refs/remotes/origin/*",
            ],
        );
        git(repo, &["update-ref", "refs/remotes/origin/main", "main"]);
        git(
            repo,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
    }

    #[test]
    fn history_measures_a_branch_from_its_fork_point() {
        let repo = init_repo();
        fake_origin_main_here(&repo);

        // Fork a branch and commit twice; one uncommitted edit on top.
        git(&repo, &["checkout", "-q", "-b", "kd/test/1"]);
        fs::write(repo.join("a.ts"), "a\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "first"]);
        fs::write(repo.join("b.ts"), "b\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "second"]);
        fs::write(repo.join("README.md"), "dirty\n").unwrap();

        let history = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None, // base defaults to the repo's default branch
            None, // default page size
            None, // the working tree's own HEAD
        )
        .expect("history");

        // A one-commit window still counts the branch's full side honestly.
        let windowed = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            Some(1),
            None,
        )
        .expect("windowed history");
        assert_eq!(windowed.commits.len(), 1);
        assert_eq!(windowed.ahead, Some(2));

        let fork = history.fork_sha.expect("a fork point");
        assert_eq!(fork.len(), 40);
        assert_eq!(history.ahead, Some(2), "branch commits counted honestly");
        // The FULL log: branch commits first, then the fork commit (init).
        assert_eq!(history.commits.len(), 3);
        assert_eq!(history.commits[0].subject, "second");
        assert_eq!(history.commits[1].subject, "first");
        assert_eq!(history.commits[2].subject, "init");
        assert_eq!(history.commits[2].sha, fork, "the fork commit is listed — the UI's boundary");

        // The since-fork file list vs the WORKING TREE includes the dirty edit.
        let files = project_git_changed_files(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            fork,
            None,
        )
        .expect("changed files");
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths.contains(&"a.ts"), "{paths:?}");
        assert!(paths.contains(&"b.ts"), "{paths:?}");
        assert!(paths.contains(&"README.md"), "{paths:?}");

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn history_browses_a_ref_without_a_checkout() {
        let repo = init_repo();
        fake_origin_main_here(&repo);

        // A branch with one commit — then BACK to main, so the ref under
        // inspection is not checked out anywhere.
        git(&repo, &["checkout", "-q", "-b", "kd/test/2"]);
        fs::write(repo.join("side.ts"), "s\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "side work"]);
        git(&repo, &["checkout", "-q", "main"]);

        let history = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            Some("kd/test/2".to_string()),
        )
        .expect("history of a foreign ref");

        assert_eq!(history.ahead, Some(1));
        assert_eq!(history.commits[0].subject, "side work");
        assert!(history.fork_sha.is_some());

        let listed = project_git_branches(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
        )
        .expect("branches");
        assert_eq!(listed.current.as_deref(), Some("main"));
        assert!(listed.branches.contains(&"kd/test/2".to_string()));

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn an_unborn_repository_has_an_empty_history_and_a_named_branch() {
        // A fresh `git init`: HEAD names `main`, and no commit exists yet.
        // Status answers here; history and branches used to fail with exit
        // 128 beside it, which read as a broken repository in the tab.
        let repo = unique_dir("unborn");
        git(&repo, &["init", "-q", "-b", "main"]);

        let history = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            None,
        )
        .expect("history of an unborn branch");
        assert_eq!(history.commits.len(), 0);
        assert_eq!(history.fork_sha, None);
        assert_eq!(history.ahead, None);

        let listed = project_git_branches(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
        )
        .expect("branches of an unborn repository");
        assert_eq!(listed.current.as_deref(), Some("main"));
        assert!(listed.branches.is_empty(), "no ref exists yet: {listed:?}");

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn legacy_branch_after_descendant_rebase_uses_the_default_merge_base() {
        let repo = init_repo();
        fake_origin_main_here(&repo);

        git(&repo, &["checkout", "-q", "-b", "kd/legacy/1"]);
        fs::write(repo.join("own.ts"), "o\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "own work"]);

        git(&repo, &["checkout", "-q", "main"]);
        fs::write(repo.join("mainline.ts"), "m\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "mainline moves"]);
        let main_tip = keepdeck_git::repo::resolve_commit(&repo, "main").unwrap();
        git(&repo, &["checkout", "-q", "kd/legacy/1"]);
        git(&repo, &["rebase", "-q", "main"]);

        let history = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            None,
        )
        .expect("legacy history after descendant rebase");

        // The branch creation reflog still points at the initial commit, which
        // remains an ancestor after this rebase. It must not outrank the current
        // merge-base with main or "mainline moves" is counted as agent work.
        assert_eq!(history.fork_sha.as_deref(), Some(main_tip.as_str()));
        assert_eq!(history.ahead, Some(1));

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn legacy_picked_base_uses_validated_creation_evidence() {
        let repo = init_repo();
        fake_origin_main_here(&repo);

        git(&repo, &["checkout", "-q", "-b", "base-feat"]);
        fs::write(repo.join("base.ts"), "b\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "base work"]);
        let base_tip = keepdeck_git::repo::resolve_commit(&repo, "HEAD").unwrap();
        git(&repo, &["checkout", "-q", "-b", "kd/legacy-picked/1"]);
        fs::write(repo.join("own.ts"), "o\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "own work"]);

        let history = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            None,
        )
        .expect("legacy picked-base history");

        assert_eq!(history.fork_sha.as_deref(), Some(base_tip.as_str()));
        assert_eq!(history.ahead, Some(1));

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn fork_comes_from_private_metadata_for_a_picked_base() {
        let repo = init_repo();
        fake_origin_main_here(&repo);
        let main_tip = keepdeck_git::repo::resolve_commit(&repo, "main").unwrap();

        // A picked base: a feature branch one commit past main…
        git(&repo, &["checkout", "-q", "-b", "base-feat"]);
        fs::write(repo.join("base.ts"), "b\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "base work"]);
        let base_tip = keepdeck_git::repo::resolve_commit(&repo, "HEAD").unwrap();

        // …and a managed agent worktree cut FROM it.
        let worktree_root = unique_dir("picked-worktrees");
        let agent = worktree_root.join("agent");
        keepdeck_git::worktree::add(&repo, &agent, "kd/picked/1", &base_tip)
            .expect("add agent worktree");
        keepdeck_git::worktree_base::record(
            &agent,
            &base_tip,
            Some("refs/heads/base-feat"),
            "refs/heads/kd/picked/1",
        )
        .expect("record private base");

        // At the base tip there is authoritatively no fork yet. Falling through
        // to origin/main here would invent one at main and count "base work".
        let untouched = project_git_history(
            agent.to_string_lossy().into_owned(),
            roots(&agent),
            false,
            None,
            None,
            None,
        )
        .expect("untouched history");
        assert_eq!(untouched.fork_sha, None);
        assert_eq!(untouched.ahead, None);

        fs::write(agent.join("own.ts"), "o\n").unwrap();
        git(&agent, &["add", "."]);
        git(&agent, &["commit", "-q", "-m", "own work"]);

        let history = project_git_history(
            agent.to_string_lossy().into_owned(),
            roots(&agent),
            false,
            None,
            None,
            None,
        )
        .expect("history");

        // The default-branch heuristic would blame the picked base's commit on
        // the agent (fork at main, ahead 2). Private metadata knows better.
        assert_eq!(history.fork_sha.as_deref(), Some(base_tip.as_str()));
        assert_eq!(history.ahead, Some(1));
        assert_eq!(history.commits[0].subject, "own work");

        // Explicit base still wins over managed metadata.
        let explicit = project_git_history(
            agent.to_string_lossy().into_owned(),
            roots(&agent),
            false,
            Some("main".to_string()),
            None,
            None,
        )
        .expect("explicit-base history");
        assert_eq!(explicit.fork_sha.as_deref(), Some(main_tip.as_str()));
        assert_eq!(explicit.ahead, Some(2), "picked base + own work");

        // Advance the SAME selected base and rebase the agent onto it. The
        // symbolic private ref follows the branch, unlike a creation reflog.
        fs::write(repo.join("base-2.ts"), "b2\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "base moves"]);
        let new_base_tip = keepdeck_git::repo::resolve_commit(&repo, "base-feat").unwrap();
        git(&agent, &["rebase", "-q", "base-feat"]);

        // Browse the branch FROM the main worktree: metadata lookup must find
        // the linked worktree in which this ref is checked out.
        let rebased = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            Some("kd/picked/1".to_string()),
        )
        .expect("history after rebase");
        assert_eq!(
            rebased.fork_sha.as_deref(),
            Some(new_base_tip.as_str())
        );
        assert_eq!(rebased.ahead, Some(1), "only the agent's own commit");

        // A pre-existing branch that merely VISITS the managed worktree keeps
        // its own default-branch fork. Worktree-private storage scopes the
        // metadata lifecycle; checkout location does not transfer ownership.
        git(&repo, &["checkout", "-q", "main"]);
        fs::write(repo.join("main-visitor.ts"), "m\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "main before visitor"]);
        let visitor_fork = keepdeck_git::repo::resolve_commit(&repo, "main").unwrap();
        git(&repo, &["checkout", "-q", "-b", "topic-visitor"]);
        fs::write(repo.join("visitor.ts"), "v\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "visitor work"]);
        git(&repo, &["checkout", "-q", "main"]);
        git(&agent, &["switch", "-q", "topic-visitor"]);

        let visitor_head = project_git_history(
            agent.to_string_lossy().into_owned(),
            roots(&agent),
            false,
            None,
            None,
            None,
        )
        .expect("visitor HEAD history");
        let visitor_named = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            Some("topic-visitor".to_string()),
        )
        .expect("visitor named-ref history");
        for visitor in [&visitor_head, &visitor_named] {
            assert_eq!(
                visitor.fork_sha.as_deref(),
                Some(visitor_fork.as_str())
            );
            assert_eq!(visitor.ahead, Some(1));
        }

        // The original managed branch remains associated with its private
        // metadata even while no worktree has it checked out.
        let original_named = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            Some("kd/picked/1".to_string()),
        )
        .expect("original managed branch while unchecked");
        assert_eq!(
            original_named.fork_sha.as_deref(),
            Some(new_base_tip.as_str())
        );
        assert_eq!(original_named.ahead, Some(1));

        keepdeck_git::worktree::remove(&repo, &agent, true).ok();
        fs::remove_dir_all(&worktree_root).ok();
        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn managed_history_survives_an_externally_deleted_worktree_directory() {
        let repo = init_repo();
        fake_origin_main_here(&repo);
        git(&repo, &["checkout", "-q", "-b", "base-stale"]);
        fs::write(repo.join("base-stale.ts"), "b\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "stale base"]);
        let base_tip = keepdeck_git::repo::resolve_commit(&repo, "HEAD").unwrap();
        let worktree_root = unique_dir("stale-history-worktrees");
        let agent = worktree_root.join("agent");
        keepdeck_git::worktree::add(&repo, &agent, "kd/stale-history/1", &base_tip)
            .expect("add agent worktree");
        keepdeck_git::worktree_base::record(
            &agent,
            &base_tip,
            Some("refs/heads/base-stale"),
            "refs/heads/kd/stale-history/1",
        )
        .expect("record private base");
        fs::write(agent.join("own.ts"), "o\n").unwrap();
        git(&agent, &["add", "."]);
        git(&agent, &["commit", "-q", "-m", "own work"]);

        fs::remove_dir_all(&agent).expect("external worktree deletion");
        let history = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            Some("kd/stale-history/1".to_string()),
        )
        .expect("history through surviving admin metadata");

        assert_eq!(history.fork_sha.as_deref(), Some(base_tip.as_str()));
        assert_eq!(history.ahead, Some(1));

        keepdeck_git::worktree::prune(&repo).ok();
        fs::remove_dir_all(&worktree_root).ok();
        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn history_on_the_base_branch_is_plain_recent_log() {
        let repo = init_repo();
        fake_origin_main_here(&repo);

        // Still ON main: merge-base(main, HEAD) == HEAD → no fork to measure.
        let history = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            None,
        )
        .expect("history");

        assert_eq!(history.fork_sha, None);
        assert_eq!(history.ahead, None);
        assert_eq!(history.commits.len(), 1, "the init commit");
        assert_eq!(history.commits[0].subject, "init");

        fs::remove_dir_all(&repo).ok();
    }

    /// A local-only legacy branch has neither private metadata nor a default
    /// branch, so there is no authoritative base from which to measure it.
    /// Its generic branch-creation reflog is intentionally ignored.
    #[test]
    fn history_measures_no_fork_when_no_default_branch_resolves() {
        let repo = init_repo();
        git(&repo, &["checkout", "-q", "-b", "feature"]);
        fs::write(repo.join("a.txt"), "a\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "work"]);

        let history = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            None,
            None,
            None,
        )
        .expect("history");

        assert_eq!(history.fork_sha, None, "no base branch means no fork");
        assert_eq!(history.ahead, None, "nothing to be ahead OF");
        assert_eq!(history.commits.len(), 2);

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn managed_metadata_resolves_without_a_remote_default_branch() {
        let repo = init_repo();
        let base = keepdeck_git::repo::resolve_commit(&repo, "main").unwrap();
        let worktree_root = unique_dir("local-only-worktrees");
        let agent = worktree_root.join("agent");
        keepdeck_git::worktree::add(&repo, &agent, "kd/local/1", &base)
            .expect("add agent worktree");
        keepdeck_git::worktree_base::record(
            &agent,
            &base,
            Some("refs/heads/main"),
            "refs/heads/kd/local/1",
        )
        .expect("record private base");

        fs::write(agent.join("own.ts"), "o\n").unwrap();
        git(&agent, &["add", "."]);
        git(&agent, &["commit", "-q", "-m", "own work"]);

        let history = project_git_history(
            agent.to_string_lossy().into_owned(),
            roots(&agent),
            false,
            None,
            None,
            None,
        )
        .expect("managed history without origin/HEAD");

        assert_eq!(history.fork_sha.as_deref(), Some(base.as_str()));
        assert_eq!(history.ahead, Some(1));

        keepdeck_git::worktree::remove(&repo, &agent, true).ok();
        fs::remove_dir_all(&worktree_root).ok();
        fs::remove_dir_all(&repo).ok();
    }

    /// An EXPLICIT base is a real base — it doesn't depend on `origin/HEAD`
    /// resolving, so the arm above must not swallow it.
    #[test]
    fn history_still_measures_an_explicit_base_without_a_default_branch() {
        let repo = init_repo();
        let root = keepdeck_git::repo::resolve_commit(&repo, "HEAD").unwrap();
        git(&repo, &["checkout", "-q", "-b", "feature"]);
        fs::write(repo.join("a.txt"), "a\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "work"]);

        let history = project_git_history(
            repo.to_string_lossy().into_owned(),
            roots(&repo),
            false,
            Some("main".to_string()),
            None,
            None,
        )
        .expect("history");

        assert_eq!(history.fork_sha, Some(root));
        assert_eq!(history.ahead, Some(1));

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn a_root_commits_parent_degrades_to_the_empty_tree() {
        for format in ["sha1", "sha256"] {
            let repo = init_repo_with_format(format);
            assert_root_diff(&repo);
            fs::remove_dir_all(repo).unwrap();
        }
    }

    fn assert_root_diff(repo: &Path) {
        let head = keepdeck_git::repo::resolve_commit(repo, "HEAD").unwrap();

        // `<root>^` resolves to nothing; the diff must still render the root
        // commit's own content instead of erroring.
        let files = project_git_changed_files(
            repo.to_string_lossy().into_owned(),
            roots(repo),
            false,
            format!("{head}^"),
            Some(head.clone()),
        )
        .expect("root-commit files");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].code, 'A');
        assert_eq!(files[0].path, "README.md");

        let diff = project_git_diff_file(
            repo.to_string_lossy().into_owned(),
            roots(repo),
            false,
            DiffRequest {
                file: "README.md".to_string(),
                staged: false,
                from: Some(format!("{head}^")),
                to: Some(head),
                orig_path: None,
            },
        )
        .expect("root-commit diff");
        assert!(diff.text.contains("+hello"), "{}", diff.text);
    }

    #[test]
    fn a_diff_request_reads_the_wire_the_host_sends() {
        // The shape src/ipc/projectGit.ts sends under `request`: camelCase,
        // an absent side as null.
        let request: DiffRequest = serde_json::from_value(serde_json::json!({
            "file": "src/a.ts",
            "staged": true,
            "from": null,
            "to": null,
            "origPath": "src/old.ts",
        }))
        .expect("the host's request");
        assert_eq!(
            request,
            DiffRequest {
                file: "src/a.ts".to_string(),
                staged: true,
                from: None,
                to: None,
                orig_path: Some("src/old.ts".to_string()),
            }
        );
    }

    // ---- event filters (pure) ----

    #[test]
    fn worktree_filter_keeps_content_edits_drops_git_and_access() {
        let nothing_skipped = |_: &Path| false;
        let edit = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(PathBuf::from("/ws/src/main.ts"));
        assert!(worktree_event_matters(&edit, &nothing_skipped));

        let git_churn = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/ws/.git/objects/ab/cdef"));
        assert!(!worktree_event_matters(&git_churn, &nothing_skipped));

        let access = Event::new(EventKind::Access(AccessKind::Any))
            .add_path(PathBuf::from("/ws/src/main.ts"));
        assert!(!worktree_event_matters(&access, &nothing_skipped));

        // An ignored tree's event is dropped; one path outside it keeps the
        // event alive.
        let under_target = |p: &Path| p.starts_with("/ws/target");
        let build = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/ws/target/debug/app.o"));
        assert!(!worktree_event_matters(&build, &under_target));
        let mixed = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/ws/target/debug/app.o"))
            .add_path(PathBuf::from("/ws/src/main.ts"));
        assert!(worktree_event_matters(&mixed, &under_target));
    }

    #[test]
    fn ignored_trees_skip_by_top_level_entry_and_forget_on_a_rule_change() {
        // Events name the REAL path; so does this test.
        let repo = fs::canonicalize(init_repo()).unwrap();
        fs::write(repo.join(".gitignore"), "target/\n").unwrap();
        fs::create_dir_all(repo.join("target/debug")).unwrap();
        fs::create_dir_all(repo.join("src")).unwrap();
        let trees = IgnoredTrees::new(&repo);

        assert!(trees.skips(&repo.join("target/debug/app.o")));
        assert!(!trees.skips(&repo.join("src/main.ts")));
        assert!(!trees.skips(&repo.join("README.md")));
        // The tree itself, and a path outside it, are never skipped.
        assert!(!trees.skips(&repo));
        assert!(!trees.skips(Path::new("/elsewhere/target/x")));

        // Rules change: the memory goes, and the new rules apply.
        fs::write(repo.join(".gitignore"), "").unwrap();
        assert!(!trees.skips(&repo.join(".gitignore")));
        assert!(!trees.skips(&repo.join("target/debug/app.o")));

        // An ignored directory with a force-added file inside is not skipped:
        // that file is tracked, and an edit to it is a status change.
        fs::write(repo.join(".gitignore"), "target/\n").unwrap();
        fs::write(repo.join("target/keep.txt"), "kept\n").unwrap();
        git(&repo, &["add", "-f", "target/keep.txt"]);
        let fresh = IgnoredTrees::new(&repo);
        assert!(!fresh.skips(&repo.join("target/keep.txt")));
        assert!(!fresh.skips(&repo.join("target/debug/app.o")));

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn watch_stays_quiet_under_an_ignored_tree() {
        let repo = init_repo();
        fs::write(repo.join(".gitignore"), "target/\n").unwrap();
        git(&repo, &["add", ".gitignore"]);
        git(&repo, &["commit", "-q", "-m", "ignore target"]);
        fs::create_dir_all(repo.join("target")).unwrap();
        let gitdir = head::git_dir(&repo).unwrap();
        let common = head::git_common_dir(&repo).unwrap();
        let (tx, rx) = mpsc::channel::<String>();
        let _set = spawn_git_watch(&repo, &gitdir, &common, "k".to_string(), Duration::ZERO, {
            move |key| {
                let _ = tx.send(key);
            }
        })
        .expect("watch");
        // The watcher is live before the writes below (delivery of a tracked
        // edit proves it), then quiet.
        fs::write(repo.join("README.md"), "edited\n").unwrap();
        rx.recv_timeout(Duration::from_secs(10)).expect("a tracked edit delivers");
        while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}

        // A build under the ignored tree: status would not change, and the
        // watcher says nothing.
        for n in 0..20 {
            fs::write(repo.join(format!("target/out-{n}.o")), "obj\n").unwrap();
        }
        assert!(
            rx.recv_timeout(Duration::from_secs(1)).is_err(),
            "an ignored tree's writes reached the webview"
        );

        // A file added by force inside the tree the watcher remembers as
        // skipped: the index move reaches the webview, and forgets the
        // memory — so an EDIT to that now-tracked file reaches it too.
        fs::write(repo.join("target/keep.txt"), "kept\n").unwrap();
        git(&repo, &["add", "-f", "target/keep.txt"]);
        rx.recv_timeout(Duration::from_secs(10)).expect("the index move delivers");
        while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}
        fs::write(repo.join("target/keep.txt"), "kept, edited\n").unwrap();
        rx.recv_timeout(Duration::from_secs(10))
            .expect("an edit to a force-added file under an ignored tree delivers");

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn gitdir_filter_keeps_index_head_refs_drops_locks() {
        let index = Event::new(EventKind::Modify(ModifyKind::Any))
            .add_path(PathBuf::from("/repo/.git/index"));
        assert!(gitdir_event_matters(&index));

        let head = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/.git/HEAD"));
        assert!(gitdir_event_matters(&head));

        let reflog = Event::new(EventKind::Modify(ModifyKind::Any))
            .add_path(PathBuf::from("/repo/.git/refs/heads/main"));
        assert!(gitdir_event_matters(&reflog));

        let lock = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/.git/index.lock"));
        assert!(!gitdir_event_matters(&lock));

        let editmsg = Event::new(EventKind::Modify(ModifyKind::Any))
            .add_path(PathBuf::from("/repo/.git/COMMIT_EDITMSG"));
        assert!(!gitdir_event_matters(&editmsg));
    }

    // ---- watch pipeline end-to-end ----

    #[test]
    fn watch_delivers_worktree_edits_and_index_changes() {
        let repo = init_repo();
        let gitdir = head::git_dir(&repo).unwrap();
        let (tx, rx) = mpsc::channel::<String>();

        let common = head::git_common_dir(&repo).unwrap();
        let _set = spawn_git_watch(
            &repo,
            &gitdir,
            &common,
            "ui-key".to_string(),
            Duration::ZERO, // no throttle in tests — assert every delivery
            move |key| {
                let _ = tx.send(key);
            },
        )
        .expect("watch");

        // A working-tree edit reaches the webview…
        fs::write(repo.join("README.md"), "edited\n").unwrap();
        let key = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("an event for the edit");
        assert_eq!(key, "ui-key");
        while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}

        // …and so does a pure index change (stage without editing anything).
        git(&repo, &["add", "README.md"]);
        rx.recv_timeout(Duration::from_secs(10))
            .expect("an event for the staging");

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn a_refused_re_watch_drops_the_earlier_watchers() {
        let repo = init_repo();
        let registry = fswatch::WatchRegistry::default();
        let key = repo.to_string_lossy().into_owned();
        let (tx, rx) = mpsc::channel::<String>();

        // Armed under a scope that allows the repo…
        arm_watch(&registry, key.clone(), &roots(&repo), false, {
            let tx = tx.clone();
            move |registered| {
                let _ = tx.send(registered);
            }
        })
        .expect("watch");
        fs::write(repo.join("README.md"), "edited\n").unwrap();
        rx.recv_timeout(Duration::from_secs(10)).expect("the first set delivers");
        while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}

        // …then re-registered under a scope that refuses it: the refusal
        // must take the earlier set with it, not leave it delivering for a
        // repo the caller was just told it may not watch.
        let refused = arm_watch(&registry, key, &[], false, move |registered| {
            let _ = tx.send(registered);
        });
        assert!(refused.is_err(), "empty roots refuse");
        fs::write(repo.join("README.md"), "edited again\n").unwrap();
        assert!(
            rx.recv_timeout(Duration::from_secs(2)).is_err(),
            "the earlier set survived the refusal"
        );

        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn refs_filter_keeps_ref_writes_drops_locks_and_access() {
        let loose = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/.git/refs/heads/kd/app/1"));
        assert!(refs_event_matters(&loose));

        let lock = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/.git/refs/heads/main.lock"));
        assert!(!refs_event_matters(&lock));

        let access = Event::new(EventKind::Access(AccessKind::Any))
            .add_path(PathBuf::from("/repo/.git/refs/heads/main"));
        assert!(!refs_event_matters(&access));
    }

    #[test]
    fn gitdir_filter_accepts_packed_refs() {
        let packed = Event::new(EventKind::Modify(ModifyKind::Any))
            .add_path(PathBuf::from("/repo/.git/packed-refs"));
        assert!(gitdir_event_matters(&packed));
    }

    #[test]
    fn watch_sees_branch_moves_made_outside_the_watched_worktree() {
        let repo = init_repo();
        let base = keepdeck_git::repo::resolve_commit(&repo, "HEAD").unwrap();

        // A linked worktree — the thing a pane actually watches.
        let wt = repo.parent().unwrap().join(format!(
            "kd-wt-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        keepdeck_git::worktree::add(&repo, &wt, "kd/watch/1", &base).expect("add worktree");

        let gitdir = head::git_dir(&wt).unwrap();
        let common = head::git_common_dir(&wt).unwrap();
        assert_ne!(gitdir, common, "a linked worktree splits the two");

        let (tx, rx) = mpsc::channel::<String>();
        let _set = spawn_git_watch(&wt, &gitdir, &common, "wt".to_string(), Duration::ZERO, {
            move |key| {
                let _ = tx.send(key);
            }
        })
        .expect("watch");

        // A branch moved IN THE MAIN REPO — nothing in the worktree's own
        // tree or private gitdir changes, only the shared refs.
        git(&repo, &["branch", "outside-news"]);
        rx.recv_timeout(Duration::from_secs(10))
            .expect("a shared-ref event within 10s");
        while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}

        // Packing the refs replaces loose files with one packed-refs swap —
        // the common-dir watcher must still deliver.
        git(&repo, &["pack-refs", "--all"]);
        rx.recv_timeout(Duration::from_secs(10))
            .expect("a packed-refs event within 10s");

        fs::remove_dir_all(&wt).ok();
        fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn throttle_swallows_a_burst() {
        let repo = init_repo();
        let gitdir = head::git_dir(&repo).unwrap();
        let (tx, rx) = mpsc::channel::<String>();

        let common = head::git_common_dir(&repo).unwrap();
        let _set = spawn_git_watch(
            &repo,
            &gitdir,
            &common,
            "k".to_string(),
            Duration::from_secs(3600), // one delivery, then the gate closes
            move |key| {
                let _ = tx.send(key);
            },
        )
        .expect("watch");

        for n in 0..20 {
            fs::write(repo.join(format!("burst-{n}.txt")), "x").unwrap();
        }

        rx.recv_timeout(Duration::from_secs(10))
            .expect("the burst's first delivery");
        assert!(
            rx.recv_timeout(Duration::from_millis(500)).is_err(),
            "everything after the first delivery must be throttled"
        );

        fs::remove_dir_all(&repo).ok();
    }
}
