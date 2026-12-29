//! Apply exactly one pinned change to an attached branch. Never pass a
//! revision expression, a ref or a list of commits to the sequencer.
use super::{
    branch,
    control::{self, Error, Outcome},
    exists, git, plan, start, Operation,
};
use crate::{
    checkout::Checkout,
    commit,
    snapshot::{self, Snapshot},
    status,
};
use keepdeck_fs::beneath::{open_dir, Kind as FileKind};
use std::fs::File;
use Error::{Changed, Unsupported};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    CherryPick,
    Revert,
}

impl Kind {
    fn verb(self) -> &'static str {
        match self {
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }

    fn stopped(self, snapshot: &Snapshot, target: &str) -> bool {
        match (self, &snapshot.operation) {
            (
                Self::CherryPick,
                Some(Operation::CherryPick {
                    head: Some(head),
                    sequenced: false,
                }),
            )
            | (
                Self::Revert,
                Some(Operation::Revert {
                    head: Some(head),
                    sequenced: false,
                }),
            ) => head == target,
            _ => false,
        }
    }
}

fn attached(checkout: &Checkout, snap: &Snapshot) -> Result<(), Error> {
    let branch = std::str::from_utf8(snap.status.branch.as_deref().ok_or(Changed)?)
        .map_err(|_| Unsupported)?;
    let name = format!("refs/heads/{branch}");
    let head = snap.status.oid.as_deref().ok_or(Changed)?;
    plan::direct(snap.refs.as_deref().ok_or(Changed)?, &name, head)?;
    if git(
        checkout.selected(),
        &["symbolic-ref", "--no-recurse", "HEAD"],
    )? != format!("{name}\n").as_bytes()
    {
        return Err(Changed);
    }
    branch::worktrees::check(checkout, &[&name]).map_err(|_| Error::Busy)?;
    control::check_symbolic_users(checkout, &name)?;
    control::check_config(checkout)?;
    plan::check_history(checkout)
}

pub fn run(
    checkout: &Checkout,
    version: &str,
    kind: Kind,
    mainline: Option<&str>,
    expected: &plan::Plan,
) -> Result<Outcome, Error> {
    let (plan, number) = plan::single(checkout, version, &expected.target, mainline)?;
    if &plan != expected {
        return Err(Changed);
    }
    let root = checkout.selected();
    let private = open_dir(&checkout.layout().private).map_err(|_| Changed)?;
    start::ready(&private, root)?;
    if exists(&private, "REBASE_HEAD", FileKind::File)? {
        return Err(Unsupported);
    }
    let index = status::index_stamp(&private).map_err(|_| Changed)?;
    let snap = control::current(checkout, version)?;
    attached(checkout, &snap)?;
    commit::Person::read(root, "GIT_COMMITTER_IDENT").map_err(|_| Unsupported)?;
    let parents = plan::parents(root, &plan.target)?;
    let parent = number.map_or_else(|| parents.first(), |n| parents.get(n - 1));
    for id in [&plan.head, &plan.target].into_iter().chain(parent) {
        branch::check_tree(root, id).map_err(|_| Unsupported)?;
    }
    // Keep incoming paths in the reviewed delta even if our branch
    // renamed an entire directory since the selected parent.
    let mut args = vec![
        "-c",
        "merge.directoryRenames=false",
        kind.verb(),
        "--no-edit",
        "--no-gpg-sign",
        "--no-rerere-autoupdate",
        "--strategy=ort",
    ];
    let number = number.map(|n| n.to_string());
    if let Some(n) = &number {
        args.extend(["--mainline", n]);
    }
    args.extend(["--", &plan.target]);
    let command = control::command(root, &args)?;
    start::ready(&private, root)?;
    control::protect_single(root, parent.map(String::as_str), &plan.target)?;
    control::current(checkout, version)?;
    if status::index_stamp(&private).map_err(|_| Changed)? != index {
        return Err(Changed);
    }
    Ok(control::dispatch(command, |success| {
        observe(
            checkout,
            &private,
            kind,
            &plan.head,
            plan.branch.as_bytes(),
            &plan.target,
            success,
        )
        .unwrap_or(Outcome::Unknown)
    }))
}

fn observe(
    checkout: &Checkout,
    private: &File,
    kind: Kind,
    head: &str,
    branch: &[u8],
    target: &str,
    success: bool,
) -> Result<Outcome, Error> {
    let root = checkout.selected();
    let snap = snapshot::read_for_index(checkout).map_err(|_| Changed)?;
    if snap.status.branch.as_deref() != Some(branch) {
        return Err(Changed);
    }
    let tip = snap.status.oid.as_deref().ok_or(Changed)?;
    if !success && tip == head && kind.stopped(&snap, target) && control::unmerged(&snap) {
        return Ok(Outcome::Conflict(snap.stop));
    }
    if !snap.status.entries.is_empty() {
        return Err(Changed);
    }
    let outcome = if success
        && snap.operation == Some(Operation::None)
        && plan::parents(root, tip)? == [head]
    {
        Outcome::Completed
    } else if !success
        && tip == head
        && (kind.stopped(&snap, target)
            || (kind == Kind::Revert && snap.operation == Some(Operation::None)))
    {
        Outcome::Empty
    } else {
        return Err(Changed);
    };
    // Apple Git can leave AUTO_MERGE on success, and no REVERT_HEAD
    // on an empty revert. Only clear state tied to the exact resulting tree.
    if exists(private, "AUTO_MERGE", FileKind::File)? {
        let tree = control::object(private, "AUTO_MERGE", tip.len())?;
        if git(root, &["rev-parse", "--verify", &format!("{tip}^{{tree}}")])?
            != format!("{tree}\n").as_bytes()
        {
            return Err(Changed);
        }
        quit(checkout, kind, &snap, tip)?;
    } else if outcome == Outcome::Empty {
        if !kind.stopped(&snap, target) {
            return Err(Changed);
        }
        quit(checkout, kind, &snap, tip)?;
    }
    Ok(outcome)
}

fn quit(checkout: &Checkout, kind: Kind, snap: &Snapshot, head: &str) -> Result<(), Error> {
    let root = checkout.selected();
    let (command, shown) = control::command(root, &[kind.verb(), "--quit"])?;
    control::current(checkout, &snap.version)?;
    crate::guard::run(command, shown, 4096)?;
    let after = snapshot::read_for_index(checkout).map_err(|_| Changed)?;
    if after.operation != Some(Operation::None)
        || after.status.oid.as_deref() != Some(head)
        || after.status.branch != snap.status.branch
        || !after.status.entries.is_empty()
    {
        return Err(Changed);
    }
    Ok(())
}

/// A matching receipt authenticates a single stopped change. Never continue
/// a sequencer or call its abort handler, even if a todo appears meanwhile.
pub fn finish(
    checkout: &Checkout,
    version: &str,
    action: control::Action,
    marker: [u8; 32],
) -> Result<Outcome, Error> {
    let root = checkout.selected();
    let private = open_dir(&checkout.layout().private).map_err(|_| Changed)?;
    let index = status::index_stamp(&private).map_err(|_| Changed)?;
    let snap = control::current(checkout, version)?;
    let (kind, target) = match &snap.operation {
        Some(Operation::CherryPick {
            head: Some(target),
            sequenced: false,
        }) => (Kind::CherryPick, target),
        Some(Operation::Revert {
            head: Some(target),
            sequenced: false,
        }) => (Kind::Revert, target),
        _ => return Err(Unsupported),
    };
    if snap.stop != Some(marker) || action == control::Action::Skip {
        return Err(Unsupported);
    }
    attached(checkout, &snap)?;
    let head = snap.status.oid.as_deref().ok_or(Changed)?;
    let branch = snap.status.branch.as_deref().ok_or(Changed)?;
    for name in [
        "index.lock",
        "HEAD.lock",
        "SQUASH_MSG",
        "MERGE_AUTOSTASH",
        "MERGE_MODE",
    ] {
        if exists(&private, name, FileKind::File)? {
            return Err(Unsupported);
        }
    }
    if snap
        .status
        .entries
        .iter()
        .any(|e| matches!(e.kind, status::StatusKind::Untracked))
    {
        return Err(Error::Dirty);
    }
    let tree = control::object(&private, "AUTO_MERGE", head.len())?;
    if action == control::Action::Continue {
        if control::unmerged(&snap) {
            return Err(Error::Unresolved);
        }
        if snap.resolved.is_empty() {
            return Err(Unsupported);
        }
        exists(&private, "COMMIT_EDITMSG", FileKind::File)?;
        super::marker(&private, "MERGE_MSG", commit::MAX_MESSAGE_BYTES as u64)?
            .ok_or(Unsupported)?;
    }
    control::check_edits(checkout, &snap, action, &tree, head, &[])?;
    let args: &[&str] = if action == control::Action::Abort {
        &["read-tree", "--reset", "-u", head]
    } else if kind == Kind::CherryPick {
        // Reuse the pinned commit, not MERGE_MSG with Git's conflict list.
        // Stripping comments would discard real subjects such as "#123".
        &[
            "commit",
            "--no-edit",
            "--cleanup=verbatim",
            "--no-gpg-sign",
            "--no-verify",
            "-C",
            target,
        ]
    } else {
        &[
            "commit",
            "--no-edit",
            "--cleanup=strip",
            "--no-gpg-sign",
            "--no-verify",
        ]
    };
    let command = control::command(root, args)?;
    let current = control::current(checkout, version)?;
    if current.stop != Some(marker) || status::index_stamp(&private).map_err(|_| Changed)? != index
    {
        return Err(Changed);
    }
    if action == control::Action::Continue {
        if snap.status.entries.is_empty() {
            return Ok(
                quit(checkout, kind, &snap, head).map_or(Outcome::Unknown, |_| Outcome::Empty)
            );
        }
        return Ok(control::dispatch(command, |success| {
            if !success {
                return Outcome::Unknown;
            }
            observe(checkout, &private, kind, head, branch, target, true)
                .unwrap_or(Outcome::Unknown)
        }));
    }
    Ok(control::dispatch(command, |success| {
        if !success {
            return Outcome::Unknown;
        }
        let Ok(reset) = snapshot::read_for_index(checkout) else {
            return Outcome::Unknown;
        };
        if !reset.status.entries.is_empty()
            || reset.stop != Some(marker)
            || !kind.stopped(&reset, target)
        {
            return Outcome::Unknown;
        }
        quit(checkout, kind, &reset, head).map_or(Outcome::Unknown, |_| Outcome::Completed)
    }))
}
