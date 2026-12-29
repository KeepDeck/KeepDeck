use super::{content, GitOperations, Pin, Reply};
use crate::domain::{
    wire::{
        GitFailure, GitIntegrationKind, GitIntegrationPlan, GitPlanEntry, GitPlanRequest,
        GitRelation,
    },
    Approval, Event, Observed, Preview,
};
use keepdeck_git::operation::plan;
use std::sync::{atomic::AtomicBool, Arc};
use uuid::Uuid;

impl GitOperations {
    pub async fn plan_integration(
        &self,
        owner: String,
        key: String,
        request: GitPlanRequest,
    ) -> Result<Arc<GitIntegrationPlan>, GitFailure> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Integration(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Approved(Approval::Integration(plan)) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }
}

impl From<GitIntegrationKind> for plan::Kind {
    fn from(kind: GitIntegrationKind) -> Self {
        match kind {
            GitIntegrationKind::Merge => Self::Merge,
            GitIntegrationKind::Rebase => Self::Rebase,
        }
    }
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: Preview,
    cancelled: &AtomicBool,
    journal: &super::journal::Journal,
    local: Option<&super::comparison::Local>,
) -> Reply {
    let request = match request {
        Preview::Contact(r) => return super::contact::preview(pin, scope, r, journal, cancelled),
        Preview::Commit(r) => return super::commit::preview(pin, scope, r, cancelled),
        Preview::Worktree(r) => return super::worktree::preview(pin, scope, r, cancelled),
        Preview::Remote(r) => return super::remote::preview(pin, scope, r, cancelled),
        Preview::Submodule(r) => return super::submodule::preview(pin, scope, r, cancelled),
        Preview::Stash(r) => return super::stash::preview(pin, scope, r, cancelled, local),
        Preview::Tag(r) => return super::tag::preview(pin, scope, r, cancelled),
        Preview::Branch(r) => return super::branch::preview(pin, scope, r, cancelled),
        Preview::Integration(r) => r,
    };
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let (plan, rewrite) = content::checked(checkout, cancelled, || {
        use crate::domain::wire::GitRewriteRequest;
        if let Some(rewrite) = request.rewrite {
            if request.kind != GitIntegrationKind::Rebase {
                return Err(GitFailure::OperationUnsupported);
            }
            let (plan, approved) = match rewrite {
                GitRewriteRequest::Plan { steps } => super::rewrite::initial(
                    checkout,
                    &request.version,
                    &request.target,
                    request.reference.as_deref(),
                    steps,
                )?,
                GitRewriteRequest::Resume { id, abort, message } => {
                    if request.reference.is_some() {
                        return Err(GitFailure::OperationUnsupported);
                    }
                    let (plan, approved, ..) = super::rewrite::Resume { id, abort, message }
                        .preview(journal, checkout, &request.version, &request.target)?;
                    (plan, approved)
                }
            };
            return Ok((plan, Some(approved)));
        }
        plan::preview(
            checkout,
            &request.version,
            request.kind.into(),
            &request.target,
            request.reference.as_deref(),
        )
        .map(|plan| (plan, None))
        .map_err(super::conflict_action::failure)
    })?;
    Ok(Observed::Approved(Approval::Integration(Arc::new(
        GitIntegrationPlan {
            scope,
            token: Uuid::new_v4().to_string(),
            version: request.version,
            kind: request.kind,
            rewrite,
            reference: request.reference,
            head: plan.head,
            target: plan.target,
            branch: plan.branch,
            published: plan.published,
            relation: match plan.relation {
                plan::Relation::Current => GitRelation::Current,
                plan::Relation::FastForward => GitRelation::FastForward,
                plan::Relation::Diverged => GitRelation::Diverged,
            },
            commits: plan
                .commits
                .into_iter()
                .map(|e| GitPlanEntry {
                    oid: e.oid,
                    subject: e.subject,
                })
                .collect(),
        },
    ))))
}

impl From<&GitIntegrationPlan> for plan::Plan {
    fn from(value: &GitIntegrationPlan) -> Self {
        Self {
            head: value.head.clone(),
            target: value.target.clone(),
            branch: value.branch.clone(),
            published: value.published,
            relation: match value.relation {
                GitRelation::Current => plan::Relation::Current,
                GitRelation::FastForward => plan::Relation::FastForward,
                GitRelation::Diverged => plan::Relation::Diverged,
            },
            commits: value
                .commits
                .iter()
                .map(|e| plan::Entry {
                    oid: e.oid.clone(),
                    subject: e.subject.clone(),
                })
                .collect(),
        }
    }
}
