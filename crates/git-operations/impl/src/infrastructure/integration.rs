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

use keepdeck_git::operation::{control, single, start};

impl GitIntegrationKind {
    fn single(self) -> Option<single::Kind> {
        match self {
            Self::CherryPick => Some(single::Kind::CherryPick),
            Self::Revert => Some(single::Kind::Revert),
            Self::Merge | Self::Rebase => None,
        }
    }

    fn range(self) -> Result<plan::Kind, control::Error> {
        match self {
            Self::Merge => Ok(plan::Kind::Merge),
            Self::Rebase => Ok(plan::Kind::Rebase),
            _ => Err(control::Error::Unsupported),
        }
    }
}

pub(super) fn run(
    checkout: &keepdeck_git::checkout::Checkout,
    approved: &GitIntegrationPlan,
    journal: &super::journal::Journal,
) -> Result<control::Outcome, control::Error> {
    if let Some(kind) = approved.kind.single() {
        return single::run(
            checkout,
            &approved.version,
            kind,
            approved.mainline.as_deref(),
            &approved.into(),
        );
    }
    let kind = approved.kind.range()?;
    let expected = approved.into();
    let remembered = journal
        .published(checkout, kind, &expected)
        .map_err(|_| control::Error::Unavailable)?;
    start::run(
        checkout,
        &approved.version,
        kind,
        remembered,
        approved.reference.as_deref(),
        &expected,
    )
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
        Preview::Discard(r) => return super::discard::preview(pin, scope, r, journal, cancelled),
        Preview::Reset(r) => return super::reset::preview(pin, scope, r, journal, cancelled),
        Preview::Stash(r) => return super::stash::preview(pin, scope, r, cancelled, local),
        Preview::Tag(r) => return super::tag::preview(pin, scope, r, cancelled),
        Preview::Branch(r) => return super::branch::preview(pin, scope, r, cancelled),
        Preview::Integration(r) => r,
    };
    preview_plan(
        pin,
        scope,
        request,
        cancelled,
        journal,
        plan::Source::Selection,
    )
}

pub(super) fn preview_plan(
    pin: &Pin,
    scope: String,
    request: GitPlanRequest,
    cancelled: &AtomicBool,
    journal: &super::journal::Journal,
    source: plan::Source<'_>,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let (plan, rewrite) = content::checked(checkout, cancelled, || {
        use crate::domain::wire::GitRewriteRequest;
        if request.kind.single().is_some() {
            if request.reference.is_some() || request.rewrite.is_some() {
                return Err(GitFailure::OperationUnsupported);
            }
            return plan::single(
                checkout,
                &request.version,
                &request.target,
                request.mainline.as_deref(),
            )
            .map(|(plan, _)| (plan, None))
            .map_err(super::conflict_action::failure);
        }
        if request.mainline.is_some() {
            return Err(GitFailure::OperationUnsupported);
        }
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
                    journal,
                )?,
                GitRewriteRequest::Acknowledge { id } => {
                    if request.reference.is_some() {
                        return Err(GitFailure::OperationUnsupported);
                    }
                    super::rewrite::acknowledge_plan(
                        journal,
                        checkout,
                        &request.version,
                        &request.target,
                        &id,
                    )?
                }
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
        let kind = request
            .kind
            .range()
            .map_err(super::conflict_action::failure)?;
        let mut plan = plan::preview_from(
            checkout,
            &request.version,
            kind,
            &request.target,
            request.reference.as_deref(),
            source,
        )
        .map_err(super::conflict_action::failure)?;
        plan.published |= journal
            .published(checkout, kind, &plan)
            .map_err(|_| GitFailure::IndexJournal)?;
        Ok((plan, None))
    })?;
    Ok(Observed::Approved(Approval::Integration(Arc::new(
        GitIntegrationPlan {
            scope,
            token: Uuid::new_v4().to_string(),
            version: request.version,
            kind: request.kind,
            mainline: request.mainline,
            rewrite,
            reference: request.reference,
            head: plan.head,
            target: plan.target,
            branch: plan.branch,
            published: plan.published,
            relation: match plan.relation {
                plan::Relation::Single => GitRelation::Single,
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
                GitRelation::Single => plan::Relation::Single,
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
