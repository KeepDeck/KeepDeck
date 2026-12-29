use super::{content, GitOperations, Pin, Reply};
use crate::domain::{
    wire::{GitFailure, GitRemote, GitRemoteAction, GitRemotePlan, GitRemoteRequest},
    Approval, Event, Observed, Preview,
};
use keepdeck_git::operation::remote;
use std::sync::{atomic::AtomicBool, Arc};
use uuid::Uuid;

impl GitOperations {
    pub async fn remotes(&self, owner: String, key: String) -> Result<Vec<GitRemote>, GitFailure> {
        match self
            .request(|ask| Event::Catalog {
                catalog: super::Catalog::Remotes,
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Remotes(list) => Ok(list),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn plan_remote(
        &self,
        owner: String,
        key: String,
        request: GitRemoteRequest,
    ) -> Result<Arc<GitRemotePlan>, GitFailure> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Remote(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Approved(Approval::Remote(plan)) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }
}

impl From<&GitRemoteAction> for remote::Action {
    fn from(value: &GitRemoteAction) -> Self {
        match value {
            GitRemoteAction::Add { name, url, push } => Self::Add {
                name: name.clone(),
                url: url.clone(),
                push: push.clone(),
            },
            GitRemoteAction::Rename { name, new_name } => Self::Rename {
                name: name.clone(),
                new_name: new_name.clone(),
            },
            GitRemoteAction::SetUrl { name, url, push } => Self::SetUrl {
                name: name.clone(),
                url: url.clone(),
                push: push.clone(),
            },
            GitRemoteAction::Remove { name } => Self::Remove { name: name.clone() },
        }
    }
}

pub(super) fn failure(error: remote::Error) -> GitFailure {
    use remote::Error::*;
    match error {
        Changed => GitFailure::Stale,
        Busy => GitFailure::Busy,
        Unsupported => GitFailure::RemoteUnsupported,
        Unavailable => GitFailure::Unavailable,
        InvalidName => GitFailure::RemoteInvalid,
        InvalidUrl => GitFailure::RemoteUrl,
        Exists => GitFailure::RemoteExists,
    }
}

pub(super) fn list(pin: &Pin, _: String, cancelled: &AtomicBool) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let remotes = content::checked(checkout, cancelled, || {
        remote::list(checkout).map_err(failure)
    })?;
    Ok(Observed::Remotes(
        remotes
            .into_iter()
            .map(|r| GitRemote {
                name: r.name,
                url: r.url,
                push: r.push,
            })
            .collect(),
    ))
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: GitRemoteRequest,
    cancelled: &AtomicBool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let plan = content::checked(checkout, cancelled, || {
        remote::preview(checkout, &request.version, &(&request.action).into()).map_err(failure)
    })?;
    Ok(Observed::Approved(Approval::Remote(Arc::new(
        GitRemotePlan {
            scope,
            token: Uuid::new_v4().to_string(),
            version: request.version,
            action: request.action,
            evidence: plan.evidence(),
            old_url: plan.old_url,
            old_push: plan.old_push,
            branches: plan.branches,
            refs: plan.refs,
        },
    ))))
}
