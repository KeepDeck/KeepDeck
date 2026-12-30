//! Authenticated reads and single-use plans for local Git tag objects.
use super::{content, GitOperations, Pin, Reply};
use crate::domain::{
    wire::{GitFailure, GitTag, GitTagAction, GitTagPlan, GitTagRequest},
    Approval, Catalog, Event, Observed, Preview,
};
use keepdeck_git::operation::tag;
use std::sync::{atomic::AtomicBool, Arc};
use uuid::Uuid;

impl GitOperations {
    pub async fn tag(
        &self,
        owner: String,
        key: String,
        version: String,
        name: String,
    ) -> Result<GitTag, GitFailure> {
        match self
            .request(|ask| Event::Catalog {
                catalog: Catalog::Tag { version, name },
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Tag(tag) => Ok(tag),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn plan_tag(
        &self,
        owner: String,
        key: String,
        request: GitTagRequest,
    ) -> Result<Arc<GitTagPlan>, GitFailure> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Tag(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Approved(Approval::Tag(plan)) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }
}

impl From<&GitTagAction> for tag::Action {
    fn from(value: &GitTagAction) -> Self {
        match value {
            GitTagAction::Create {
                name,
                commit,
                message,
            } => Self::Create {
                name: name.clone(),
                commit: commit.clone(),
                message: message.clone(),
            },
            GitTagAction::Delete { name, oid } => Self::Delete {
                name: name.clone(),
                oid: oid.clone(),
            },
        }
    }
}

impl From<tag::Tag> for GitTag {
    fn from(value: tag::Tag) -> Self {
        Self {
            name: value.name,
            oid: value.oid,
            commit: value.commit,
            message: value.message,
        }
    }
}

pub(super) fn failure(error: tag::Error) -> GitFailure {
    use tag::Error::*;
    match error {
        Changed => GitFailure::Stale,
        Busy => GitFailure::Busy,
        Unsupported => GitFailure::TagUnsupported,
        Unavailable => GitFailure::Unavailable,
        InvalidName => GitFailure::TagInvalid,
        InvalidMessage => GitFailure::TagMessage,
        Exists => GitFailure::TagExists,
        Identity => GitFailure::TagIdentity,
        Signing => GitFailure::TagSigning,
    }
}

pub(super) fn read(pin: &Pin, version: &str, name: &str, cancelled: &AtomicBool) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    content::checked(checkout, cancelled, || {
        tag::read(checkout, version, name)
            .map(|t| Observed::Tag(t.into()))
            .map_err(failure)
    })
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: GitTagRequest,
    cancelled: &AtomicBool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let plan = content::checked(checkout, cancelled, || {
        tag::preview(checkout, &request.version, &(&request.action).into()).map_err(failure)
    })?;
    Ok(Observed::Approved(Approval::Tag(Arc::new(GitTagPlan {
        scope,
        token: Uuid::new_v4().to_string(),
        version: request.version,
        deleting: matches!(request.action, GitTagAction::Delete { .. }),
        action: request.action,
        evidence: plan.evidence(),
        tag: plan.tag.into(),
    }))))
}
