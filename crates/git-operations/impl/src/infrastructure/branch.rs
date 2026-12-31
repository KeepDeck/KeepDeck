use super::{content, GitOperations, Pin, Reply};
use crate::domain::{
    wire::{GitBranchAction, GitBranchPlan, GitBranchRefusal, GitBranchRequest, GitFailure},
    Approval, Event, Observed, Preview,
};
use keepdeck_git::operation::branch;
use std::sync::{atomic::AtomicBool, Arc};
use uuid::Uuid;

impl GitOperations {
    pub async fn plan_branch(
        &self,
        owner: String,
        key: String,
        request: GitBranchRequest,
    ) -> Result<Arc<GitBranchPlan>, GitBranchRefusal> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Branch(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Approved(Approval::Branch(plan)) => Ok(plan),
            Observed::BranchOccupied(occupied) => Err(GitBranchRefusal::Occupied { occupied }),
            _ => Err(GitFailure::Unavailable.into()),
        }
    }
}

impl From<&GitBranchAction> for branch::Action {
    fn from(value: &GitBranchAction) -> Self {
        match value {
            GitBranchAction::Create { name } => Self::Create { name: name.clone() },
            GitBranchAction::Restore { name } => Self::Restore { name: name.clone() },
            GitBranchAction::Rename { name } => Self::Rename { name: name.clone() },
            GitBranchAction::Delete => Self::Delete,
            GitBranchAction::Switch => Self::Switch,
            GitBranchAction::Detach => Self::Detach,
        }
    }
}

pub(super) fn failure(error: branch::Error) -> GitFailure {
    use branch::Error::*;
    match error {
        Changed => GitFailure::Stale,
        Busy => GitFailure::Busy,
        ExternalFilter => GitFailure::ExternalFilter,
        Unsupported => GitFailure::OperationUnsupported,
        Unavailable => GitFailure::Unavailable,
        Dirty => GitFailure::OperationDirty,
        InvalidName => GitFailure::BranchInvalid,
        Exists => GitFailure::BranchExists,
        Active => GitFailure::BranchActive,
        Unmerged => GitFailure::BranchUnmerged,
        Occupied(_) => GitFailure::BranchOccupied,
    }
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: GitBranchRequest,
    cancelled: &AtomicBool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    content::checked(checkout, cancelled, || {
        let plan = match branch::preview(
            checkout,
            &request.version,
            &(&request.action).into(),
            &request.target,
            request.reference.as_deref(),
        ) {
            Ok(plan) => plan,
            Err(branch::Error::Occupied(owner)) => {
                let id = owner.and_then(|owner| owner.worktree_id(checkout));
                return Ok(Observed::BranchOccupied(id));
            }
            Err(error) => return Err(failure(error)),
        };
        Ok(Observed::Approved(Approval::Branch(Arc::new(
            GitBranchPlan {
                scope,
                token: Uuid::new_v4().to_string(),
                version: request.version,
                action: request.action,
                reference: request.reference,
                evidence: plan.evidence(),
                head: plan.head,
                target: plan.target,
                branch: plan.branch,
            },
        ))))
    })
}
