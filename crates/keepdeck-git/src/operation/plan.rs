//! Read-only preview of a merge into the checked-out branch or a linear
//! rebase of that branch onto a commit from the visible graph.
use super::{control::Error, git, oid, Operation};
use crate::{
    checkout::Checkout,
    cmd, guard,
    refs::Reference,
    snapshot::{self, Snapshot, SnapshotError},
    GitError,
};
use keepdeck_fs::beneath::{open_dir, stat_beneath};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use Error::{Busy, Changed, Dirty, Unavailable, Unsupported};

const MAX_COMMITS: usize = 256;
const MAX_BYTES: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Merge,
    Rebase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Relation {
    Single,
    Current,
    FastForward,
    Diverged,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub head: String,
    pub target: String,
    pub branch: String,
    pub relation: Relation,
    /// Incoming commits for merge or fast-forward, otherwise the linear replay, parents first.
    pub commits: Vec<Entry>,
    /// A remote-tracking ref contains at least one commit to replay.
    pub published: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    pub oid: String,
    pub subject: String,
}

fn observe(checkout: &Checkout, version: &str) -> Result<Snapshot, Error> {
    observe_for(checkout, version, Source::Selection)
}

fn observe_for(checkout: &Checkout, version: &str, source: Source<'_>) -> Result<Snapshot, Error> {
    let snap = snapshot::read_for_index(checkout).map_err(|e| match e {
        SnapshotError::Changed => Changed,
        SnapshotError::Unavailable => Unavailable,
    })?;
    if snap.version != version {
        return Err(Changed);
    }
    if snap.operation != Some(Operation::None) {
        return Err(Busy);
    }
    if snap.status.detached || snap.status.submodules_unchecked {
        return Err(Unsupported);
    }
    if !matches!(source, Source::Pull { .. }) && !snap.status.entries.is_empty() {
        return Err(Dirty);
    }
    check_history(checkout)?;
    Ok(snap)
}

pub(crate) fn check_history(checkout: &Checkout) -> Result<(), Error> {
    // A boundary or graft can change ancestry without moving either tip.
    let common = open_dir(&checkout.layout().common).map_err(|_| Unavailable)?;
    for file in ["shallow", "info/grafts"] {
        if !stat_beneath(&common, Path::new(file)).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            return Err(Unsupported);
        }
    }
    if !git(
        checkout.selected(),
        &[
            "for-each-ref",
            "--count=1",
            "--format=%(objectname)",
            "refs/replace/",
        ],
    )?
    .is_empty()
    {
        return Err(Unsupported);
    }
    Ok(())
}

pub(super) fn direct(refs: &[Reference], name: &str, expected: &str) -> Result<(), Error> {
    if !name.starts_with("refs/heads/") && !name.starts_with("refs/remotes/") {
        return Err(Unsupported);
    }
    let entry = refs
        .iter()
        .find(|r| r.name == name.as_bytes())
        .ok_or(Changed)?;
    if entry.symbolic.is_some() {
        return Err(Unsupported);
    }
    if entry.oid != expected {
        return Err(Changed);
    }
    Ok(())
}

// Subtract the pinned graph tips from one commit. No output means at
// least one of those tips reaches it. Never use --all (includes private
// namespaces) or pass a user-provided ref as a revision expression.
pub(super) fn reachable<'a>(
    root: &Path,
    id: &str,
    tips: impl Iterator<Item = &'a str>,
) -> Result<bool, Error> {
    all_reachable(root, std::iter::once(id), tips)
}

/// One graph walk for the union of all positive commits.
pub(super) fn all_reachable<'a, 'b>(
    root: &Path,
    ids: impl Iterator<Item = &'a str>,
    tips: impl Iterator<Item = &'b str>,
) -> Result<bool, Error> {
    crate::graph::all_reachable(root, ids, tips, None).map_err(|_| Unavailable)
}

fn common_base(root: &Path, head: &str, target: &str) -> Result<String, Error> {
    let result = match guard::read(root, &["merge-base", "--all", "--", head, target], 65) {
        Err(GitError::Command {
            status: Some(1), ..
        }) => return Err(Unsupported),
        other => other?,
    };
    if result.truncated {
        return Err(Unsupported);
    }
    // Require exactly one best base, including in a criss-cross history.
    oid(
        result.bytes.strip_suffix(b"\n").ok_or(Unsupported)?,
        head.len(),
    )
    .ok_or(Unsupported)
}

fn entries(
    root: &Path,
    tip: &str,
    exclude: &str,
    linear_base: Option<&str>,
) -> Result<Vec<Entry>, Error> {
    // Merge and rebase previews require the entire range. Ask for one
    // extra record so an overflow cannot look like a complete list.
    read_entries(root, tip, Some(exclude), linear_base, MAX_COMMITS + 1, None)
}

/// Show the newest bounded window, parents first. An independent count
/// makes truncation explicit, including a new branch's full history.
pub(super) fn window(
    root: &Path,
    tip: &str,
    exclude: Option<&str>,
    total: u64,
    cancelled: &AtomicBool,
) -> Result<Vec<Entry>, Error> {
    let count = total.min(MAX_COMMITS as u64) as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let entries = read_entries(root, tip, exclude, None, count, Some(cancelled))?;
    if entries.len() != count {
        return Err(Changed);
    }
    Ok(entries)
}

fn read_entries(
    root: &Path,
    tip: &str,
    exclude: Option<&str>,
    linear_base: Option<&str>,
    count: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<Entry>, Error> {
    let limit = format!("--max-count={count}");
    let excluded = exclude.map(|id| format!("^{id}"));
    let mut args = vec![
        "log",
        "--topo-order",
        "--reverse",
        &limit,
        "-z",
        "--no-decorate",
        "--no-notes",
        "--no-color",
        "--no-show-signature",
        "--no-patch",
        "--no-ext-diff",
        "--no-textconv",
        "--encoding=UTF-8",
        "--format=%H%x00%P%x00%s",
        tip,
    ];
    args.extend(excluded.as_deref());
    args.push("--");
    let (git, shown) = guard::command(root, &args);
    let result = cmd::run_interruptible(
        git,
        std::process::Stdio::null(),
        shown,
        Some(MAX_BYTES),
        Some(cmd::GIT_TIMEOUT),
        cancelled,
    )?;
    if result.truncated {
        return Err(Unsupported);
    }
    let raw = result.bytes.strip_suffix(&[0]).ok_or(Unavailable)?;
    let mut fields = raw.split(|b| *b == 0);
    let mut commits: Vec<Entry> = Vec::new();
    while let Some(id) = fields.next() {
        if commits.len() >= MAX_COMMITS {
            return Err(Unsupported);
        }
        let parents = fields.next().ok_or(Unavailable)?;
        let subject = fields.next().ok_or(Unavailable)?;
        if let Some(base) = linear_base {
            let previous = commits.last().map_or(base, |c| c.oid.as_str());
            if parents != previous.as_bytes() {
                return Err(Unsupported);
            }
        }
        commits.push(Entry {
            oid: oid(id, tip.len()).ok_or(Unavailable)?,
            subject: String::from_utf8_lossy(subject).into_owned(),
        });
    }
    if commits.last().is_none_or(|last| last.oid != tip) {
        return Err(Unavailable);
    }
    Ok(commits)
}

fn current_branch(
    checkout: &Checkout,
    snap: Snapshot,
) -> Result<(String, String, Vec<Reference>), Error> {
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    let root = checkout.selected();
    let head = snap.status.oid.ok_or(Unsupported)?;
    let refs = snap.refs.ok_or(Unsupported)?;
    let branch = String::from_utf8(snap.status.branch.ok_or(Unsupported)?.into_vec())
        .map_err(|_| Unsupported)?;
    let current = format!("refs/heads/{branch}");
    direct(&refs, &current, &head)?;
    if git(root, &["symbolic-ref", "--no-recurse", "HEAD"])? != format!("{current}\n").as_bytes() {
        return Err(Unsupported);
    }
    Ok((head, branch, refs))
}

/// Observe an externally recovered checkout without attempting a replay.
/// Hidden index changes must not qualify as a clean worktree.
pub fn recovered(checkout: &Checkout, version: &str) -> Result<Plan, Error> {
    let (head, branch, _) = current_branch(checkout, observe(checkout, version)?)?;
    super::control::protect_untracked(checkout.selected(), None, &[])?;
    super::control::current(checkout, version)?;
    Ok(Plan {
        target: head.clone(),
        head,
        branch,
        relation: Relation::Current,
        commits: Vec::new(),
        published: false,
    })
}

fn destination(
    checkout: &Checkout,
    snap: Snapshot,
    target: &str,
    reference: Option<&str>,
) -> Result<(String, String, String, Vec<Reference>), Error> {
    let root = checkout.selected();
    let (head, branch, refs) = current_branch(checkout, snap)?;
    let target = oid(target.as_bytes(), head.len())
        .filter(|id| !id.bytes().any(|b| b.is_ascii_uppercase()))
        .ok_or(Unsupported)?;
    if let Some(name) = reference {
        direct(&refs, name, &target)?;
    }
    if git(root, &["cat-file", "-t", &target])? != b"commit\n"
        || !reachable(
            root,
            &target,
            refs.iter().filter_map(|r| r.commit.as_deref()),
        )?
    {
        return Err(Unsupported);
    }
    Ok((head, target, branch, refs))
}

/// Select one visible change, including the root and unrelated histories.
/// The caller names an exact parent. Only Git receives its one-based index.
pub fn single(
    checkout: &Checkout,
    version: &str,
    target: &str,
    mainline: Option<&str>,
) -> Result<(Plan, Option<usize>), Error> {
    let (head, target, branch, _) =
        destination(checkout, observe(checkout, version)?, target, None)?;
    let root = checkout.selected();
    let parents = parents(root, &target)?;
    let number = match (parents.len(), mainline) {
        (0 | 1, None) => None,
        (2.., Some(parent)) => Some(
            1 + parents
                .iter()
                .position(|oid| oid == parent)
                .ok_or(Unsupported)?,
        ),
        _ => return Err(Unsupported),
    };
    let parent = mainline.or_else(|| parents.first().map(String::as_str));
    super::control::protect_single(root, parent, &target)?;
    let commits = read_entries(root, &target, None, None, 1, None)?;
    if commits.len() != 1 || commits[0].oid != target {
        return Err(Changed);
    }
    observe(checkout, version)?;
    Ok((
        Plan {
            head,
            target,
            branch,
            relation: Relation::Single,
            commits,
            published: false,
        },
        number,
    ))
}

pub(crate) fn parents(root: &Path, target: &str) -> Result<Vec<String>, Error> {
    let line = git(root, &["rev-list", "--parents", "-1", target, "--"])?;
    let mut ids = line
        .strip_suffix(b"\n")
        .ok_or(Unsupported)?
        .split(|b| *b == b' ');
    if ids.next() != Some(target.as_bytes()) {
        return Err(Changed);
    }
    ids.map(|id| oid(id, target.len()).ok_or(Unsupported))
        .collect()
}

/// The caller must repeat this read under the write permit before starting.
pub fn preview(
    checkout: &Checkout,
    version: &str,
    kind: Kind,
    target: &str,
    reference: Option<&str>,
) -> Result<Plan, Error> {
    preview_from(
        checkout,
        version,
        kind,
        target,
        reference,
        Source::Selection,
    )
}

#[derive(Clone, Copy)]
pub enum Source<'a> {
    Selection,
    /// Tracking tips displaced by this download.
    Pull {
        previous: &'a [&'a str],
    },
}

pub fn preview_from(
    checkout: &Checkout,
    version: &str,
    kind: Kind,
    target: &str,
    reference: Option<&str>,
    source: Source<'_>,
) -> Result<Plan, Error> {
    let root = checkout.selected();
    let snap = observe_for(checkout, version, source)?;
    let dirty = !snap.status.entries.is_empty();
    let (head, target, branch, refs) = destination(checkout, snap, target, reference)?;
    let base = common_base(root, &head, &target)?;
    let relation = if base == target {
        Relation::Current
    } else if dirty {
        return Err(Dirty);
    } else if base == head {
        Relation::FastForward
    } else {
        Relation::Diverged
    };
    let (commits, published) = match (relation, kind) {
        (Relation::Current, _) => (Vec::new(), false),
        (Relation::Diverged, Kind::Rebase) => {
            let commits = entries(root, &head, &target, Some(&base))?;
            // In a verified linear chain, every later commit contains the first.
            let previous: &[&str] = match source {
                Source::Selection => &[],
                Source::Pull { previous } => previous,
            };
            let remotes = refs
                .iter()
                .filter(|r| r.name.starts_with(b"refs/remotes/"))
                .map(|r| r.oid.as_str())
                .chain(previous.iter().copied());
            let published = reachable(root, &commits.first().ok_or(Unavailable)?.oid, remotes)?;
            (commits, published)
        }
        _ => (entries(root, &target, &head, None)?, false),
    };
    if relation != Relation::Current {
        super::control::check_integration(checkout, kind)?;
        // Status omits edits hidden by assume-unchanged or skip-worktree.
        // Use the same index and collision check for preview and execution.
        let mut picks = Vec::new();
        if kind == Kind::Rebase && relation == Relation::Diverged {
            picks.extend(commits.iter().map(|entry| entry.oid.clone()));
        }
        super::control::protect_untracked(root, Some(&target), &picks)?;
    }
    observe_for(checkout, version, source)?;
    Ok(Plan {
        head,
        target,
        branch,
        relation,
        commits,
        published,
    })
}

/// An interactive replay selects the parent of the first change. A normal
/// rebase onto the same ancestor must still report Current without a replay.
pub fn rewrite(
    checkout: &Checkout,
    version: &str,
    target: &str,
    reference: Option<&str>,
) -> Result<(Plan, Vec<String>), Error> {
    let mut plan = preview(checkout, version, Kind::Rebase, target, reference)?;
    if plan.relation != Relation::Current || plan.head == plan.target {
        return Err(Unsupported);
    }
    // Current is a no-op for an ordinary rebase but a replay here.
    super::control::check_integration(checkout, Kind::Rebase)?;
    let root = checkout.selected();
    plan.commits = entries(root, &plan.head, &plan.target, Some(&plan.target))?;
    let refs = observe(checkout, version)?.refs.ok_or(Unsupported)?;
    let remotes = refs
        .iter()
        .filter(|r| r.name.starts_with(b"refs/remotes/"))
        .map(|r| r.oid.as_str());
    plan.published = reachable(root, &plan.commits.first().ok_or(Unsupported)?.oid, remotes)?;
    // Read bodies separately so a preview of ordinary merge or pull doesn't
    // load private messages. Demand an exact match to the checked chain.
    let range = format!("{}..{}", plan.target, plan.head);
    let output = guard::read(
        root,
        &[
            "log",
            "--reverse",
            "--no-decorate",
            "--no-notes",
            "--no-color",
            "--no-show-signature",
            "--no-patch",
            "--no-ext-diff",
            "--no-textconv",
            "--encoding=UTF-8",
            "-z",
            "--format=%H%x00%B",
            &range,
            "--",
        ],
        MAX_BYTES,
    )?;
    if output.truncated {
        return Err(Unsupported);
    }
    let mut fields = output
        .bytes
        .strip_suffix(&[0])
        .ok_or(Unsupported)?
        .split(|b| *b == 0);
    let mut messages = Vec::new();
    for entry in &plan.commits {
        if fields.next() != Some(entry.oid.as_bytes()) {
            return Err(Changed);
        }
        let text =
            std::str::from_utf8(fields.next().ok_or(Unsupported)?).map_err(|_| Unsupported)?;
        messages.push(text.to_owned());
    }
    if fields.next().is_some() {
        return Err(Unsupported);
    }
    observe(checkout, version)?;
    Ok((plan, messages))
}
