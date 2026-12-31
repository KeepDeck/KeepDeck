//! Execute one explicit action on a stopped, ordinary two-head merge or
//! linear pick rebase. The caller serializes the whole repository and pins
//! the active workspace for the duration of this call.
use super::plan::Kind as Integration;
use super::{exists, marker, oid, Operation, Progress, RebaseBackend};
use crate::checkout::Checkout;
use crate::index::Inputs;
use crate::snapshot::{self, Snapshot, SnapshotError};
use crate::status::{self, StatusKind};
use crate::{commit, compare, guard, GitError};
use keepdeck_fs::beneath::{open_beneath, open_dir, Kind};
use std::collections::HashSet;
use std::fs::File;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Continue,
    Skip,
    Abort,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Completed,
    Empty,
    Conflict(Option<[u8; 32]>),
    /// The command was dispatched but its final effect was not confirmed.
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    Unresolved,
    ExternalFilter,
    Dirty,
    Unsupported,
    Unavailable,
    Busy,
}

use Error::{Busy, Changed, Dirty, Unavailable, Unresolved, Unsupported};

impl From<SnapshotError> for Error {
    fn from(error: SnapshotError) -> Self {
        match error {
            SnapshotError::Changed => Changed,
            SnapshotError::Unavailable => Unavailable,
            SnapshotError::ExternalFilter => Self::ExternalFilter,
        }
    }
}

impl From<GitError> for Error {
    fn from(_: GitError) -> Self {
        Unavailable
    }
}

fn required(dir: &File, name: &str, limit: u64) -> Result<Vec<u8>, Error> {
    marker(dir, name, limit)
        .map_err(|_| Unsupported)?
        .ok_or(Unsupported)
}

pub(super) fn object(dir: &File, name: &str, width: usize) -> Result<String, Error> {
    let raw = required(dir, name, 128)?;
    oid(raw.strip_suffix(b"\n").ok_or(Unsupported)?, width).ok_or(Unsupported)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Metadata,
    WorkingTree,
}

// guard::guarded_command disables clean/process drivers and hooks. A
// checkout may additionally smudge, invoke a merge driver or change which
// conditional config is active when HEAD is reattached. Refuse these before
// any worktree comparison. The guard supplies core.hooksPath itself.
pub(super) fn check_config_and_hooks(
    checkout: &Checkout,
    extra_hooks: &[&'static str],
    access: Access,
) -> Result<commit::Requirements, Error> {
    let keys = guard::read(
        checkout.selected(),
        &[
            "config",
            "--includes",
            "--name-only",
            "-z",
            "--get-regexp",
            r"^(core\.hookspath$|hook\.|filter\.|merge\..*\.driver$|includeif\.onbranch:|diff\..*\.textconv$|branch\..*\.mergeoptions$)",
        ],
        16 * 1024,
    )?;
    if keys.truncated {
        return Err(Unsupported);
    }
    // Git can apply attributes from the destination tree. The absence of
    // filter attributes in today's checkout cannot clear a file update.
    let mut guarded = false;
    for key in keys.bytes.split_inclusive(|&byte| byte == 0) {
        match key {
            b"core.hookspath\0" if !guarded => guarded = true,
            key if key.starts_with(b"filter.") => {
                if access == Access::WorkingTree {
                    return Err(Error::ExternalFilter);
                }
            }
            _ => return Err(Unsupported),
        }
    }
    if !guarded {
        return Err(Unsupported);
    }
    let policy = commit::requirements_with_hooks(checkout, &AtomicBool::new(false), extra_hooks)?;
    if policy.hooks {
        return Err(Unsupported);
    }
    Ok(policy)
}

pub(super) fn check_config(checkout: &Checkout) -> Result<(), Error> {
    check_access(checkout, Access::WorkingTree)
}

pub(super) fn check_access(checkout: &Checkout, access: Access) -> Result<(), Error> {
    if check_config_and_hooks(checkout, &[], access)?.signing {
        return Err(Unsupported);
    }
    Ok(())
}

pub(super) fn check_integration(checkout: &Checkout, kind: Integration) -> Result<(), Error> {
    let events: &[&str] = match kind {
        Integration::Merge => &["pre-merge-commit", "post-merge"],
        Integration::Rebase => &["pre-rebase", "post-checkout", "post-rewrite"],
    };
    if check_config_and_hooks(checkout, events, Access::WorkingTree)?.signing {
        return Err(Unsupported);
    }
    // The guarded command disables repository-selected verifiers. Without a
    // trusted verifier we cannot honor a required check, even on a fast-forward.
    if kind == Integration::Merge {
        let verify = super::git(
            checkout.selected(),
            &[
                "config",
                "--includes",
                "--type=bool",
                "--default=false",
                "--get",
                "merge.verifySignatures",
            ],
        )
        .map_err(|_| Unsupported)?;
        if verify != b"false\n" {
            return Err(Unsupported);
        }
    }
    Ok(())
}

fn inspect(root: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    let (cmd, shown) = guard::guarded_command(root, args)?;
    let result = guard::run(cmd, shown, compare::MAX_BYTES)?;
    if result.truncated {
        return Err(Unsupported);
    }
    Ok(result.bytes)
}

pub(super) fn index_and_others(root: &Path) -> Result<Vec<u8>, Error> {
    inspect(
        root,
        &[
            "ls-files",
            "-v",
            "-z",
            "--cached",
            "--others",
            "--directory",
        ],
    )
}

// A hard reset can remove ignored paths. Only allow untracked entries
// outside the top-level names restored by reset or changed by a later
// pick. Use the same conservative boundary for file/directory conflicts.
pub(super) fn protect_untracked(
    root: &Path,
    reset: Option<&str>,
    remaining: &[String],
) -> Result<(), Error> {
    let mut checks = Vec::new();
    if let Some(target) = reset {
        checks.push(vec!["ls-tree", "-z", "--name-only", target, "--"]);
    }
    if !remaining.is_empty() {
        let mut args = vec![
            "-c",
            "log.showSignature=false",
            "log",
            "--no-walk=unsorted",
            "--format=",
            "--name-only",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--root",
            "-z",
        ];
        args.extend(remaining.iter().map(String::as_str));
        args.push("--");
        checks.push(args);
    }
    protect_paths(root, &checks)
}

// An ordinary log of a merge can report no paths at all. Both single
// operations use the delta against exactly the approved mainline parent.
// With no parent the whole root commit is the delta.
pub(super) fn protect_single(
    root: &Path,
    parent: Option<&str>,
    target: &str,
) -> Result<(), Error> {
    let Some(parent) = parent else {
        return protect_untracked(root, Some(target), &[]);
    };
    protect_paths(root, &[vec![
        "diff-tree",
        "--no-commit-id",
        "--name-only",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "-r",
        "-z",
        parent,
        target,
        "--",
    ]])
}

fn protect_paths(root: &Path, checks: &[Vec<&str>]) -> Result<(), Error> {
    // Refuse skip-worktree and assume-unchanged even with clean status.
    let listing = index_and_others(root)?;
    let top = |path: &[u8]| {
        let name = path.split(|c| *c == b'/').next().ok_or(Unsupported)?;
        if name.is_empty() || !name.is_ascii() {
            return Err(Unsupported);
        }
        Ok(name.to_ascii_lowercase())
    };
    let mut others = HashSet::new();
    for row in listing.split_inclusive(|b| *b == 0) {
        let row = row.strip_suffix(&[0]).ok_or(Unsupported)?;
        match row.first() {
            Some(b'H' | b'M') => {}
            Some(b'?') => {
                if !checks.is_empty() {
                    others.insert(top(row.strip_prefix(b"? ").ok_or(Unsupported)?)?);
                }
            }
            _ => return Err(Unsupported),
        }
    }
    if others.is_empty() {
        return Ok(());
    }
    for args in checks {
        let paths = inspect(root, args)?;
        for row in paths.split_inclusive(|b| *b == 0) {
            if others.contains(&top(row.strip_suffix(&[0]).ok_or(Unsupported)?)?) {
                return Err(Dirty);
            }
        }
    }
    Ok(())
}

pub(super) fn check_edits(
    checkout: &Checkout,
    snapshot: &Snapshot,
    action: Action,
    tree: &str,
    original: &str,
    remaining: &[String],
) -> Result<(), Error> {
    let root = checkout.selected();
    let continuing = action == Action::Continue;
    let status = &snapshot.status;
    if status.submodules_unchecked {
        return Err(Unsupported);
    }
    if status.entries.iter().any(|e| {
        !matches!(e.kind, StatusKind::Unmerged(_) | StatusKind::Untracked) && e.unstaged != '.'
    }) {
        return Err(Dirty);
    }
    let reset = match action {
        Action::Continue => None,
        Action::Skip => status.oid.as_deref(),
        Action::Abort => Some(original),
    };
    let remaining = if action == Action::Abort {
        &[][..]
    } else {
        remaining
    };
    if action == Action::Abort
        && matches!(
            snapshot.operation,
            Some(Operation::CherryPick { .. } | Operation::Revert { .. })
        )
    {
        // A single pick or revert keeps HEAD in place. read-tree restores
        // only its index delta, including unmerged paths and staged deletes.
        protect_paths(root, &[vec![
            "diff-index",
            "--cached",
            "--name-only",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=none",
            "-z",
            original,
            "--",
        ]])?;
    } else {
        protect_untracked(root, reset, remaining)?;
    }

    // AUTO_MERGE is the tree written by ort when it stopped. Cleanly
    // merged staged files belong to that tree. Only paths whose original
    // stages this snapshot tied to the current step may differ on Continue.
    // Even --no-optional-locks diff can refresh the unmerged index.
    // Compare actual content on a bounded copy, never the live index.
    let scratch = tempfile::tempdir().map_err(|_| Unavailable)?;
    let index = scratch.path().join("index");
    let mut inputs = Inputs::index_only(checkout.layout()).map_err(|_| Unsupported)?;
    inputs.seed(&index).map_err(|_| Unavailable)?;
    let (mut git, shown) = guard::guarded_command(
        root,
        &[
            "-c",
            "diff.autoRefreshIndex=true",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--no-relative",
            "--ignore-submodules=none",
            "--name-only",
            "-z",
            tree,
            "--",
        ],
    )?;
    git.env("GIT_INDEX_FILE", index);
    let delta = guard::run(git, shown, compare::MAX_BYTES)?;
    if delta.truncated {
        return Err(Unsupported);
    }
    for record in delta.bytes.split_inclusive(|b| *b == 0) {
        let path = record.strip_suffix(&[0]).ok_or(Unsupported)?;
        if !continuing
            || snapshot
                .resolved
                .binary_search_by(|name| name.as_slice().cmp(path))
                .is_err()
        {
            return Err(Dirty);
        }
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct Plan {
    step: Option<Progress>,
    branch: Vec<u8>,
    original: String,
    remaining: Vec<String>,
}

fn linear_rebase(
    private: &File,
    snapshot: &Snapshot,
    progress: Progress,
    stopped: &str,
    onto: &str,
) -> Result<Plan, Error> {
    let dir = open_beneath(private, Path::new("rebase-merge")).map_err(|_| Unsupported)?;
    // Reject extra sequencer options, including strategy commands, signing,
    // autostash, squash/fixup state and additional refs to update or delete.
    for entry in rustix::fs::Dir::read_from(&dir).map_err(|_| Unavailable)? {
        let entry = entry.map_err(|_| Unavailable)?;
        let name = std::str::from_utf8(entry.file_name().to_bytes()).map_err(|_| Unsupported)?;
        match name {
            "." | ".." => continue,
            "author-script"
            | "done"
            | "drop_redundant_commits"
            | "keep_redundant_commits"
            | "end"
            | "git-rebase-todo"
            | "git-rebase-todo.backup"
            | "head-name"
            | "interactive"
            | "message"
            | "msgnum"
            | "no-reschedule-failed-exec"
            | "onto"
            | "orig-head"
            | "patch"
            | "rewritten-list"
            | "stopped-sha" => {}
            _ => return Err(Unsupported),
        }
        if !exists(&dir, name, Kind::File).map_err(|_| Unsupported)? {
            return Err(Changed);
        }
    }

    let width = stopped.len();
    let original = object(&dir, "orig-head", width)?;
    let name = required(&dir, "head-name", 4096)?;
    let name = name.strip_suffix(b"\n").ok_or(Unsupported)?;
    let branch = name.strip_prefix(b"refs/heads/").ok_or(Unsupported)?;
    if !snapshot.status.detached
        || object(&dir, "stopped-sha", width)? != stopped
        || object(private, "ORIG_HEAD", width)? != original
        || !snapshot
            .refs
            .iter()
            .flatten()
            .any(|r| r.name == name && r.symbolic.is_none() && r.oid == original)
    {
        return Err(Changed);
    }
    // A user may already have committed manually while the todo still
    // names the stopped step. Never reset that new HEAD.
    let rewritten = marker(&dir, "rewritten-list", 1024 * 1024)?;
    let expected = match rewritten.as_deref() {
        None => onto.as_bytes(),
        Some(bytes) => bytes
            .strip_suffix(b"\n")
            .and_then(|b| b.rsplit(|c| *c == b' ').next())
            .ok_or(Unsupported)?,
    };
    if snapshot.status.oid.as_deref().map(str::as_bytes) != Some(expected) {
        return Err(Changed);
    }

    // Only the original sequence of full-ID picks, with no executable
    // instructions. Progress alone omits the remaining todo's contents.
    let done = required(&dir, "done", 1024 * 1024)?;
    let todo = required(&dir, "git-rebase-todo", 1024 * 1024)?;
    let backup = required(&dir, "git-rebase-todo.backup", 2 * 1024 * 1024)?;
    let rest = backup
        .strip_prefix(&done[..])
        .and_then(|b| b.strip_prefix(&todo[..]))
        .ok_or(Unsupported)?;
    if !rest.starts_with(b"\n") || !done.ends_with(b"\n") {
        return Err(Unsupported);
    }
    let mut count = 0;
    let mut remaining = Vec::new();
    for line in done
        .split_inclusive(|b| *b == b'\n')
        .chain(todo.split_inclusive(|b| *b == b'\n'))
    {
        let pick = line
            .strip_suffix(b"\n")
            .and_then(|b| b.strip_prefix(b"pick "))
            .ok_or(Unsupported)?;
        let id = pick.split(|b| *b == b' ').next().ok_or(Unsupported)?;
        let pick = oid(id, width).ok_or(Unsupported)?;
        if line.contains(&0) || remaining.len() >= 256 {
            return Err(Unsupported);
        }
        count += 1;
        if count == progress.step && id != stopped.as_bytes() {
            return Err(Unsupported);
        }
        if count > progress.step {
            remaining.push(pick);
        }
    }
    if count != progress.total
        || done.iter().filter(|b| **b == b'\n').count() != progress.step as usize
    {
        return Err(Unsupported);
    }
    Ok(Plan {
        step: Some(progress),
        branch: branch.to_vec(),
        original,
        remaining,
    })
}

fn plan(private: &File, snapshot: &Snapshot, action: Action) -> Result<Plan, Error> {
    let head = snapshot.status.oid.as_deref().ok_or(Unsupported)?;
    match snapshot.operation.as_ref() {
        Some(Operation::Merge { heads }) if heads.len() == 1 && action != Action::Skip => {
            let branch = snapshot.status.branch.as_deref().ok_or(Unsupported)?;
            if object(private, "ORIG_HEAD", head.len())? != head {
                return Err(Changed);
            }
            Ok(Plan {
                step: None,
                branch: branch.to_vec(),
                original: head.to_owned(),
                remaining: Vec::new(),
            })
        }
        Some(Operation::Rebase {
            backend: RebaseBackend::Merge,
            progress,
            head: Some(stopped),
            onto: Some(onto),
        }) => linear_rebase(private, snapshot, *progress, stopped, onto),
        _ => Err(Unsupported),
    }
}

pub(super) fn unmerged(snapshot: &Snapshot) -> bool {
    snapshot
        .status
        .entries
        .iter()
        .any(|e| matches!(e.kind, StatusKind::Unmerged(_)))
}

fn outcome(checkout: &Checkout, plan: &Plan, action: Action, exit: bool) -> Outcome {
    let Ok(after) = snapshot::read_for_index(checkout) else {
        return Outcome::Unknown;
    };
    if exit
        && after.operation == Some(Operation::None)
        && !unmerged(&after)
        && after.status.branch.as_deref() == Some(plan.branch.as_slice())
        && (action != Action::Abort || after.status.oid.as_ref() == Some(&plan.original))
    {
        return Outcome::Completed;
    }
    if !exit && action != Action::Abort && unmerged(&after) {
        if let (
            Some(previous),
            Some(Operation::Rebase {
                backend: RebaseBackend::Merge,
                progress,
                head: Some(_),
                ..
            }),
        ) = (plan.step, after.operation)
        {
            if progress.step > previous.step && progress.total == previous.total {
                return Outcome::Conflict(after.stop);
            }
        }
    }
    Outcome::Unknown
}

// Refuse a non-local worktree HEAD and symbolic users outside the
// namespaces in the snapshot, including another remote's HEAD.
pub(crate) fn check_symbolic_users(checkout: &Checkout, reference: &str) -> Result<(), Error> {
    use super::branch::{folded, worktrees};
    worktrees::check(checkout, &[]).map_err(|_| Unsupported)?;
    let target = folded(reference);
    let same_ref = |name: &[u8]| {
        if name.is_empty() {
            return false;
        }
        name.eq_ignore_ascii_case(reference.as_bytes())
            || (!name.is_ascii() || !reference.is_ascii())
                && std::str::from_utf8(name).is_ok_and(|s| folded(s) == target)
    };
    worktrees::check_private_users(checkout, same_ref).map_err(|_| Unsupported)?;
    let links = guard::read(
        checkout.selected(),
        &["for-each-ref", "--format=%(symref)"],
        1024 * 1024,
    )?;
    if links.truncated
        || links
            .bytes
            .split(|b| *b == b'\n')
            .any(same_ref)
    {
        return Err(Unsupported);
    }
    Ok(())
}

pub(super) fn current(checkout: &Checkout, version: &str) -> Result<Snapshot, Error> {
    let snapshot = snapshot::read_for_index(checkout)?;
    if snapshot.version != version {
        return Err(Changed);
    }
    Ok(snapshot)
}

/// Run once. An error precedes dispatch. An uncertain reply must be
/// reconciled by observing the checkout again, never by retrying the write.
pub fn run(checkout: &Checkout, version: &str, action: Action) -> Result<Outcome, Error> {
    let root = checkout.selected();
    if root != checkout.layout().root {
        return Err(Unsupported);
    }
    checkout.verify().map_err(|_| Changed)?;
    let private = open_dir(&checkout.layout().private).map_err(|_| Changed)?;
    if exists(&private, "index.lock", Kind::File)? || exists(&private, "HEAD.lock", Kind::File)? {
        return Err(Busy);
    }
    let before = status::index_stamp(&private).map_err(|_| Unavailable)?;
    let snapshot = current(checkout, version)?;
    if action == Action::Continue && unmerged(&snapshot) {
        return Err(Unresolved);
    }
    let head = snapshot.status.oid.as_deref().ok_or(Unsupported)?;
    let tree = object(&private, "AUTO_MERGE", head.len())?;
    if exists(&private, "MERGE_AUTOSTASH", Kind::File)?
        || exists(&private, "SQUASH_MSG", Kind::File)?
    {
        return Err(Unsupported);
    }
    if action == Action::Continue {
        if snapshot.resolved.is_empty() {
            return Err(Unsupported);
        }
        // Git may overwrite the previous message when committing.
        exists(&private, "COMMIT_EDITMSG", Kind::File)?;
        required(&private, "MERGE_MSG", commit::MAX_MESSAGE_BYTES as u64)?;
    }
    let merge = matches!(snapshot.operation, Some(Operation::Merge { .. }));
    if action == Action::Abort {
        check_config(checkout)?;
    } else {
        check_integration(
            checkout,
            if merge {
                Integration::Merge
            } else {
                Integration::Rebase
            },
        )?;
    }
    let initial = plan(&private, &snapshot, action)?;
    check_edits(
        checkout,
        &snapshot,
        action,
        &tree,
        &initial.original,
        &initial.remaining,
    )?;
    let verb = if merge { "merge" } else { "rebase" };
    let flag = match action {
        Action::Continue => "--continue",
        Action::Skip => "--skip",
        Action::Abort => "--abort",
    };
    let git = command(root, &[verb, flag])?;
    // Both refs and external edits may change during preflight. Marker
    // files (especially todo) are not part of the status version.
    let latest = current(checkout, version)?;
    let plan = plan(&private, &latest, action)?;
    if plan != initial || object(&private, "AUTO_MERGE", head.len())? != tree {
        return Err(Changed);
    }
    checkout.verify().map_err(|_| Changed)?;
    if status::index_stamp(&private).map_err(|_| Unavailable)? != before {
        return Err(Changed);
    }
    Ok(dispatch(git, |success| {
        outcome(checkout, &plan, action, success)
    }))
}

pub(super) fn command(root: &Path, args: &[&str]) -> Result<(Command, Vec<String>), Error> {
    let mut options = vec![
        "-c",
        "commit.gpgSign=false",
        "-c",
        "merge.verifySignatures=false",
        "-c",
        "rerere.enabled=false",
        "-c",
        "submodule.recurse=false",
        "-c",
        "notes.rewrite.rebase=false",
        "-c",
        "rebase.updateRefs=false",
        "-c",
        "gc.auto=0",
        "-c",
        "maintenance.auto=false",
    ];
    options.extend_from_slice(args);
    let (mut git, shown) = guard::guarded_command(root, &options)?;
    git.env("GIT_EDITOR", ":")
        .env("GIT_SEQUENCE_EDITOR", "false")
        .env("GIT_MERGE_AUTOEDIT", "no")
        .env_remove("GIT_EXTERNAL_DIFF")
        .env_remove("GIT_NOTES_REWRITE_REF");
    Ok((git, shown))
}

/// Edits use only validated full ref names and exact object ids. After
/// dispatch any missing acknowledgement has an uncertain outcome.
pub(super) fn transaction(root: &Path, edits: &str) -> Result<bool, Error> {
    use crate::cmd;
    use std::io::{Seek, Write};
    let mut input = tempfile::tempfile().map_err(|_| Unavailable)?;
    writeln!(input, "start\n{edits}prepare\ncommit").map_err(|_| Unavailable)?;
    input.rewind().map_err(|_| Unavailable)?;
    let args = &["update-ref", "--no-deref", "--stdin"];
    let (cmd, shown) = command(root, args)?;
    Ok(cmd::run_interruptible(
        cmd,
        input.into(),
        shown,
        Some(128),
        Some(cmd::GIT_TIMEOUT),
        None,
    )
    .is_ok_and(|out| !out.truncated && out.bytes == b"start: ok\nprepare: ok\ncommit: ok\n"))
}

pub(super) fn dispatch(
    (git, shown): (Command, Vec<String>),
    verify: impl FnOnce(bool) -> Outcome,
) -> Outcome {
    match guard::run(git, shown, compare::MAX_BYTES) {
        Ok(out) if !out.truncated => verify(true),
        Err(GitError::Command {
            status: Some(1), ..
        }) => verify(false),
        _ => Outcome::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    fn git(root: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(root)
            .env_clear()
            .env("PATH", keepdeck_env::augmented_path())
            .env("HOME", root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TEMPLATE_DIR", "")
            .env("GIT_EDITOR", ":")
            .args(args)
            .output()
            .unwrap();
        let expected = if matches!(args, ["merge", "topic"] | ["rebase", "main"]) {
            1
        } else {
            0
        };
        assert_eq!(out.status.code(), Some(expected), "{args:?}: {out:?}");
    }

    fn stopped(root: &Path, rebase: bool) -> Checkout {
        git(root, &["init", "-qb", "main"]);
        git(root, &["config", "user.name", "Test"]);
        git(root, &["config", "user.email", "test@example.invalid"]);
        git(root, &["config", "core.editor", "touch editor-ran"]);
        fs::write(root.join(".gitignore"), "node_modules/\nlater\n").unwrap();
        for name in ["one", "two", "other"] {
            fs::write(root.join(name), "base\n").unwrap();
        }
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", "base"]);
        git(root, &["checkout", "-qb", "topic"]);
        for name in ["one", "two"] {
            if rebase && name == "two" {
                fs::write(root.join("later"), "tracked\n").unwrap();
                git(root, &["add", "-f", "later"]);
            }
            fs::write(root.join(name), "topic\n").unwrap();
            git(root, &["commit", "-qam", name]);
        }
        git(root, &["checkout", "-q", "main"]);
        fs::write(root.join("one"), "main\n").unwrap();
        if rebase {
            fs::write(root.join("two"), "main\n").unwrap();
        }
        git(root, &["commit", "-qam", "main"]);
        if rebase {
            git(root, &["checkout", "-q", "topic"]);
            git(root, &["rebase", "main"]);
        } else {
            git(root, &["merge", "topic"]);
        }
        fs::create_dir(root.join("node_modules")).unwrap();
        fs::write(root.join("node_modules/ignored"), "keep\n").unwrap();
        Checkout::open(root).unwrap()
    }

    fn resolve(root: &Path, file: &str) {
        fs::write(root.join(file), "manual\n").unwrap();
        git(root, &["add", file]);
    }

    fn version(checkout: &Checkout) -> String {
        snapshot::read_for_index(checkout).unwrap().version
    }

    fn apply(checkout: &Checkout, action: Action) -> Result<Outcome, Error> {
        run(checkout, &version(checkout), action)
    }

    #[test]
    fn merge_preserves_the_automatic_stage_but_refuses_unrelated_staged_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let checkout = stopped(root, false);
        let old = version(&checkout);
        assert_eq!(run(&checkout, &old, Action::Continue), Err(Unresolved));
        assert_eq!(apply(&checkout, Action::Skip), Err(Unsupported));
        resolve(root, "one");
        assert_eq!(run(&checkout, &old, Action::Continue), Err(Changed));
        resolve(root, "other");
        assert_eq!(apply(&checkout, Action::Continue), Err(Dirty));
        assert_eq!(apply(&checkout, Action::Abort), Err(Dirty));
        assert_eq!(fs::read(root.join("other")).unwrap(), b"manual\n");
        git(root, &["restore", "--staged", "--worktree", "other"]);
        assert_eq!(apply(&checkout, Action::Continue), Ok(Outcome::Completed));
        assert!(!root.join("editor-ran").exists());
        assert_eq!(fs::read(root.join("one")).unwrap(), b"manual\n");
        assert_eq!(fs::read(root.join("two")).unwrap(), b"topic\n");
        assert_eq!(
            fs::read(root.join("node_modules/ignored")).unwrap(),
            b"keep\n"
        );
        git(root, &["merge-base", "--is-ancestor", "topic", "main"]);
    }

    #[test]
    fn merge_abort_restores_the_original_tree_and_refuses_a_locked_index() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let checkout = stopped(root, false);
        let token = version(&checkout);
        let lock = root.join(".git/index.lock");
        fs::write(&lock, "external").unwrap();
        assert_eq!(run(&checkout, &token, Action::Abort), Err(Busy));
        assert_eq!(fs::read(&lock).unwrap(), b"external");
        fs::remove_file(lock).unwrap();
        assert_eq!(
            run(&checkout, &token, Action::Abort),
            Ok(Outcome::Completed)
        );
        assert_eq!(fs::read(root.join("one")).unwrap(), b"main\n");
        assert_eq!(fs::read(root.join("two")).unwrap(), b"base\n");
    }

    #[test]
    fn rebase_stops_again_then_continues_the_new_step() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let checkout = stopped(root, true);
        assert_eq!(apply(&checkout, Action::Continue), Err(Unresolved));
        resolve(root, "one");
        assert!(matches!(
            apply(&checkout, Action::Continue),
            Ok(Outcome::Conflict(Some(_)))
        ));
        resolve(root, "two");
        assert_eq!(apply(&checkout, Action::Continue), Ok(Outcome::Completed));
        assert!(!root.join("editor-ran").exists());
        assert_eq!(fs::read(root.join("one")).unwrap(), b"manual\n");
        assert_eq!(fs::read(root.join("two")).unwrap(), b"manual\n");
    }

    #[test]
    fn only_a_lone_valid_rebase_head_on_an_attached_branch_is_inactive() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let checkout = stopped(root, true);
        let marker = root.join(".git/REBASE_HEAD");
        let id = fs::read(&marker).unwrap();
        git(root, &["rebase", "--abort"]);
        let state = || crate::operation::read(&checkout).unwrap();
        fs::write(&marker, &id).unwrap();
        assert_eq!(state(), Operation::None);
        assert_eq!(fs::read(&marker).unwrap(), id);
        let msg = root.join(".git/MERGE_MSG");
        fs::write(&msg, "interrupted").unwrap();
        assert_eq!(state(), Operation::Incomplete);
        fs::remove_file(msg).unwrap();
        fs::write(&marker, "truncated\n").unwrap();
        assert_eq!(state(), Operation::Incomplete);
        git(root, &["checkout", "-q", "--detach"]);
        fs::write(&marker, id).unwrap();
        assert_eq!(state(), Operation::Incomplete);
    }

    #[test]
    fn skip_then_abort_preserves_manual_work_and_restores_the_original_branch() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let checkout = stopped(root, true);
        let one = root.join("one");
        let initial = fs::read(&one).unwrap();
        let index = || fs::read(root.join(".git/index")).unwrap();
        let original = index();
        let later = root.join("later");
        fs::write(&later, "ignored\n").unwrap();
        for action in [Action::Skip, Action::Abort] {
            assert_eq!(apply(&checkout, action), Err(Dirty));
            assert_eq!(fs::read(&later).unwrap(), b"ignored\n");
        }
        fs::remove_file(later).unwrap();
        fs::write(&one, "manual\n").unwrap();
        assert_eq!(apply(&checkout, Action::Skip), Err(Dirty));
        assert_eq!(fs::read(&one).unwrap(), b"manual\n");
        assert_eq!(index(), original);
        fs::write(&one, initial).unwrap();
        assert!(matches!(
            apply(&checkout, Action::Skip),
            Ok(Outcome::Conflict(Some(_)))
        ));
        assert_eq!(fs::read(&one).unwrap(), b"main\n");
        fs::write(root.join("other"), "external\n").unwrap();
        assert_eq!(apply(&checkout, Action::Abort), Err(Dirty));
        assert_eq!(fs::read(root.join("other")).unwrap(), b"external\n");
        git(root, &["restore", "other"]);
        assert_eq!(apply(&checkout, Action::Abort), Ok(Outcome::Completed));
        assert_eq!(fs::read(&one).unwrap(), b"topic\n");
        assert_eq!(fs::read(root.join("two")).unwrap(), b"topic\n");
        assert_eq!(
            fs::read(root.join("node_modules/ignored")).unwrap(),
            b"keep\n"
        );
    }

    #[test]
    fn commands_and_signing_are_never_inherited_from_the_stopped_operation() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let checkout = stopped(root, true);
        let todo = root.join(".git/rebase-merge/git-rebase-todo");
        let original = fs::read(&todo).unwrap();
        let token = version(&checkout);
        fs::write(&todo, "exec touch ran\n").unwrap();
        assert_eq!(run(&checkout, &token, Action::Skip), Err(Unsupported));
        fs::write(&todo, original).unwrap();
        for (key, value, reason) in [
            ("commit.gpgSign", "true", Unsupported),
            ("filter.custom.smudge", "touch ran", Error::ExternalFilter),
            ("merge.custom.driver", "touch ran", Unsupported),
            ("hook.custom.command", "touch ran", Unsupported),
        ] {
            git(root, &["config", key, value]);
            assert_eq!(run(&checkout, &token, Action::Skip), Err(reason), "{key}");
            git(root, &["config", "--unset", key]);
        }
        let hook = root.join(".git/hooks/pre-commit");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(&hook, "#!/bin/sh\ntouch ran\n").unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(apply(&checkout, Action::Skip), Err(Unsupported));
        assert!(!root.join("ran").exists());
        assert_eq!(version(&checkout), token);
    }
}
