use super::{control, identity, list, prepare, Action, Checkout, Error, Error::*, Plan};
use crate::{guard, repo};
use std::io::ErrorKind;
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResultState {
    Completed,
    Partial,
    Unknown,
}

fn absent(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

fn observed(checkout: &Checkout, plan: &Plan) -> Result<ResultState, Error> {
    use ResultState::*;
    let common = &checkout.layout().common;
    if checkout.selected() != plan.repo
        || identity(common)? != plan.common
        || identity(&plan.repo)? != plan.root
    {
        return Err(Changed);
    }
    let rows = list(checkout)?;
    let source = rows.iter().find(|row| row.path == plan.path);
    let at = match &plan.action {
        Action::Move { path, .. } => {
            if source.is_some() || !absent(&plan.path) {
                return Ok(Unknown);
            }
            path
        }
        Action::Remove { .. } => {
            if source.is_some() || !absent(&plan.path) {
                return Ok(Unknown);
            }
            // Only the saved tip is observable once Git removed the private log.
            super::remove::check_head(checkout, plan, None)?;
            return Ok(Completed);
        }
        _ => &plan.path,
    };
    if let Some(parent) = plan.parent {
        if identity(at.parent().ok_or(Changed)?)? != parent {
            return Err(Changed);
        }
    }
    let Some(row) = rows.iter().find(|r| r.path == *at) else {
        return Ok(
            if let Action::Create {
                new_branch: true,
                branch,
                ..
            } = &plan.action
            {
                if repo::branch_exists(&plan.repo, branch)? {
                    Partial
                } else {
                    Unknown
                }
            } else {
                Unknown
            },
        );
    };
    let (source, admin) = row.linked(common)?;
    if plan.source.is_some_and(|id| id != source)
        || plan.admin.is_some_and(|id| id != admin)
        || row.main
        || row.bare
        || row.prunable
        || row.head.as_ref() != Some(&plan.head)
        || row.branch != plan.branch
        || row.locked != matches!(plan.action, Action::Lock { .. })
    {
        return Ok(Unknown);
    }
    if matches!(
        plan.action,
        Action::Create { .. } | Action::Detach { .. } | Action::Move { .. }
    ) {
        super::clean(common, at, None)?;
    }
    Ok(Completed)
}

/// Crash recovery is observation only. The pathname may have been reused.
pub fn reconcile(checkout: &Checkout, plan: &Plan) -> ResultState {
    observed(checkout, plan).unwrap_or(ResultState::Unknown)
}

/// The lifecycle worker holds the common lock and both path reservations.
/// Any failure after dispatch requires reconciliation, never a blind retry.
pub fn run(checkout: &Checkout, plan: &Plan) -> Result<ResultState, Error> {
    let path = plan.path.to_str().ok_or(Unsupported)?;
    let args = match &plan.action {
        Action::Create {
            branch,
            commit,
            new_branch: true,
            ..
        } => vec![
            "worktree",
            "add",
            "--no-track",
            "-b",
            branch,
            "--",
            path,
            commit,
        ],
        // The fully qualified spelling detaches HEAD on older Git.
        Action::Create { branch, .. } => vec!["worktree", "add", "--", path, branch],
        Action::Detach { commit, .. } => vec!["worktree", "add", "--detach", "--", path, commit],
        Action::Move { path: dest, .. } => vec![
            "worktree",
            "move",
            "--",
            path,
            dest.to_str().ok_or(Unsupported)?,
        ],
        Action::Lock { .. } => vec!["worktree", "lock", "--", path],
        Action::Unlock { .. } => vec!["worktree", "unlock", "--", path],
        Action::Remove { .. } => vec!["worktree", "remove", "--", path],
    };
    let (mut git, shown) = control::command(checkout.selected(), &args)?;
    let (current, removal) = prepare(checkout, &plan.action)?;
    if &current != plan {
        return Err(Changed);
    }
    if let Some(config) = &removal {
        config.configure_removal(&mut git, checkout.layout())?;
    }
    let success = guard::run(git, shown, 64 * 1024).is_ok_and(|output| !output.truncated);
    let state = reconcile(checkout, plan);
    Ok(if !success && state == ResultState::Completed {
        ResultState::Unknown
    } else {
        state
    })
}
