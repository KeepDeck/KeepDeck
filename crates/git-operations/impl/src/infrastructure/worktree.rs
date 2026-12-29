use super::{content, GitOperations, Pin, Reply};
use crate::domain::wire::{GitConflictOutcome, GitTarget};
use crate::domain::{
    wire::{GitFailure, GitWorktree, GitWorktreeAction, GitWorktreePlan, GitWorktreeRequest},
    Approval, Event, Observed, Preview,
};
use keepdeck_git::checkout::Checkout;
use keepdeck_git::operation::worktree;
use std::sync::{atomic::AtomicBool, Arc};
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

fn prepare(
    checkout: &Checkout,
    version: &str,
    action: &GitWorktreeAction,
) -> Result<worktree::Plan, GitFailure> {
    // A clean status alone does not establish that removing a directory is safe.
    if matches!(action, GitWorktreeAction::Remove { .. }) {
        return Err(GitFailure::WorktreeUnsupported);
    }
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
