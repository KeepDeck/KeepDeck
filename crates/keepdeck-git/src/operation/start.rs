//! Start one confirmed merge or linear rebase under the caller's repository lock.
use super::control::{self, Error, Outcome};
use super::plan::{self, Kind, Plan, Relation};
use super::{exists, git, Operation, RebaseBackend};
use crate::checkout::Checkout;
use crate::{snapshot, status};
use keepdeck_fs::beneath::{open_dir, Kind as FileKind};
use std::fs::File;
use std::path::Path;

use Error::{Busy, Changed, Unsupported};

pub(super) fn ready(private: &File, root: &Path) -> Result<(), Error> {
    // Both previous-tip verification and conflict controls need Git's
    // file-backed ORIG_HEAD and AUTO_MERGE markers.
    let (table, _) = super::format(&git(
        root,
        &[
            "rev-parse",
            "--show-ref-format",
            "--show-object-format=storage",
        ],
    )?)?;
    if table {
        return Err(Unsupported);
    }
    for name in ["index.lock", "HEAD.lock", "ORIG_HEAD.lock"] {
        if exists(private, name, FileKind::File)? {
            return Err(Busy);
        }
    }
    for name in [
        "MERGE_AUTOSTASH",
        "SQUASH_MSG",
        "MERGE_MSG",
        "MERGE_MODE",
        "AUTO_MERGE",
    ] {
        if exists(private, name, FileKind::File)? {
            return Err(Unsupported);
        }
    }
    for name in ["ORIG_HEAD", "COMMIT_EDITMSG"] {
        exists(private, name, FileKind::File)?;
    }
    Ok(())
}

fn completed(root: &Path, tip: &str, plan: &Plan, kind: Kind) -> bool {
    if plan.relation == Relation::FastForward {
        return tip == plan.target;
    }
    // A successful merge must have exactly the approved parents. For a
    // replay, walk the approved number of first parents back to the base.
    match kind {
        Kind::Merge => {
            let parents = format!("{tip} {} {}\n", plan.head, plan.target);
            git(root, &["rev-list", "--parents", "-1", tip, "--"])
                .is_ok_and(|bytes| bytes == parents.as_bytes())
        }
        Kind::Rebase => {
            let base = format!("{tip}~{}", plan.commits.len());
            git(root, &["rev-parse", "--verify", &base])
                .is_ok_and(|bytes| bytes.strip_suffix(b"\n") == Some(plan.target.as_bytes()))
        }
    }
}

fn outcome(checkout: &Checkout, private: &File, kind: Kind, plan: &Plan, success: bool) -> Outcome {
    let Ok(after) = snapshot::read_for_index(checkout) else {
        return Outcome::Unknown;
    };
    if control::object(private, "ORIG_HEAD", plan.head.len()).as_ref() != Ok(&plan.head) {
        return Outcome::Unknown;
    }
    let attached = after.status.branch.as_deref() == Some(plan.branch.as_bytes());
    let unmerged = control::unmerged(&after);
    if success {
        if attached
            && after.operation == Some(Operation::None)
            && !unmerged
            && after
                .status
                .oid
                .as_deref()
                .is_some_and(|tip| completed(checkout.selected(), tip, plan, kind))
        {
            return Outcome::Completed;
        }
    } else if unmerged && plan.relation == Relation::Diverged {
        match (kind, after.operation) {
            (Kind::Merge, Some(Operation::Merge { heads }))
                if attached
                    && after.status.oid.as_ref() == Some(&plan.head)
                    && heads.as_slice() == std::slice::from_ref(&plan.target) =>
            {
                return Outcome::Conflict(after.stop)
            }
            (
                Kind::Rebase,
                Some(Operation::Rebase {
                    backend: RebaseBackend::Merge,
                    progress,
                    head: Some(stopped),
                    onto: Some(onto),
                }),
            ) if after.status.detached
                && onto == plan.target
                && progress.total as usize == plan.commits.len()
                && plan
                    .commits
                    .get(progress.step as usize - 1)
                    .is_some_and(|entry| entry.oid == stopped) =>
            {
                return Outcome::Conflict(after.stop)
            }
            _ => {}
        }
    }
    Outcome::Unknown
}

/// Recompute the full approved preview under the caller's lock. Never
/// follow a moving ref in the command and never replay a lost response.
pub fn run(
    checkout: &Checkout,
    version: &str,
    kind: Kind,
    previously_published: bool,
    reference: Option<&str>,
    expected: &Plan,
) -> Result<Outcome, Error> {
    // Cover the index flags inspected by preview, even if the status
    // version would remain identical after a concurrent index replacement.
    let private = open_dir(&checkout.layout().private).map_err(|_| Changed)?;
    let before = status::index_stamp(&private).map_err(|_| Error::Unavailable)?;
    let mut plan = plan::preview(checkout, version, kind, &expected.target, reference)?;
    plan.published |= previously_published;
    if &plan != expected {
        return Err(Changed);
    }
    if plan.relation == Relation::Current {
        return Ok(Outcome::Completed);
    }
    let root = checkout.selected();
    ready(&private, root)?;
    let command = match kind {
        Kind::Merge => {
            let mode = if plan.relation == Relation::FastForward {
                "--ff-only"
            } else {
                "--no-ff"
            };
            control::command(
                root,
                &[
                    "merge",
                    mode,
                    "--strategy=ort",
                    "--no-edit",
                    "--no-autostash",
                    "--no-overwrite-ignore",
                    "--no-gpg-sign",
                    "--no-verify-signatures",
                    "--no-stat",
                    "--",
                    &plan.target,
                ],
            )?
        }
        Kind::Rebase => control::command(
            root,
            &[
                // A custom instruction format can inject new todo lines.
                "-c",
                "rebase.instructionFormat=%s",
                "-c",
                "rebase.abbreviateCommands=false",
                // The conflict controls accept only a pick sequence without exec retries.
                "-c",
                "rebase.rescheduleFailedExec=false",
                "rebase",
                "--merge",
                "--no-autostash",
                "--no-autosquash",
                "--no-rebase-merges",
                "--no-fork-point",
                "--no-gpg-sign",
                "--no-update-refs",
                "--reapply-cherry-picks",
                "--empty=keep",
                "--",
                &plan.target,
            ],
        )?,
    };
    control::current(checkout, version)?;
    // Hooks and config are outside the status version.
    control::check_integration(checkout, kind)?;
    if status::index_stamp(&private).map_err(|_| Error::Unavailable)? != before {
        return Err(Changed);
    }
    Ok(control::dispatch(command, |success| {
        outcome(checkout, &private, kind, &plan, success)
    }))
}
