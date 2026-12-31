use super::{content, GitOperations, Pin, Reply};
use crate::domain::{
    wire::{
        GitFailure, GitRemote, GitRemoteAction, GitRemotePlan, GitRemoteRequest, GitTrackingPlan,
        GitTrackingTip,
    },
    Approval, Event, Observed, Preview,
};
use keepdeck_git::{
    checkout::Checkout,
    operation::{
        control::Outcome,
        remote::{self, upstream},
    },
};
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

enum Command<'a> {
    Config(remote::Action),
    Track(upstream::Action),
    Forget(&'a str, &'a str),
}

impl<'a> From<&'a GitRemoteAction> for Command<'a> {
    fn from(value: &'a GitRemoteAction) -> Self {
        use remote::Action;
        match value {
            GitRemoteAction::SetUpstream {
                branch,
                remote,
                merge,
            } => Self::Track(upstream::Action::Set {
                branch: branch.clone(),
                remote: remote.clone(),
                merge: merge.clone(),
            }),
            GitRemoteAction::UnsetUpstream { branch } => Self::Track(upstream::Action::Unset {
                branch: branch.clone(),
            }),
            GitRemoteAction::ForgetTracking { remote, merge } => Self::Forget(remote, merge),
            GitRemoteAction::Add { name, url, push } => Self::Config(Action::Add {
                name: name.clone(),
                url: url.clone(),
                push: push.clone(),
            }),
            GitRemoteAction::Rename { name, new_name } => Self::Config(Action::Rename {
                name: name.clone(),
                new_name: new_name.clone(),
            }),
            GitRemoteAction::SetUrl { name, url, push } => Self::Config(Action::SetUrl {
                name: name.clone(),
                url: url.clone(),
                push: push.clone(),
            }),
            GitRemoteAction::Remove { name } => Self::Config(Action::Remove { name: name.clone() }),
        }
    }
}

impl From<upstream::Target> for GitTrackingTip {
    fn from(t: upstream::Target) -> Self {
        Self {
            reference: t.reference,
            oid: t.oid,
        }
    }
}

pub(super) fn run(
    checkout: &Checkout,
    plan: &GitRemotePlan,
    journal: &super::journal::Journal,
) -> Result<Outcome, GitFailure> {
    let retired = plan.retired_tracking();
    if !retired.is_empty() {
        let snapshot =
            keepdeck_git::snapshot::read_for_index(checkout).map_err(|_| GitFailure::Stale)?;
        if snapshot.version != plan.version {
            return Err(GitFailure::Stale);
        }
        let refs = snapshot.refs.ok_or(GitFailure::RemoteUnsupported)?;
        journal
            .retire_tracking(checkout, &refs, &retired)
            .map_err(|_| GitFailure::IndexJournal)?;
    }
    let version = &plan.version;
    let proof = &plan.evidence;
    match Command::from(&plan.action) {
        Command::Config(action) => remote::run(checkout, version, &action, proof),
        Command::Track(action) => upstream::run(checkout, version, &action, proof),
        Command::Forget(remote, merge) => {
            upstream::forget::run(checkout, version, remote, merge, proof)
        }
    }
    .map_err(failure)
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
    let version = &request.version;
    let (evidence, old_url, old_push, branches, refs, tracking) =
        content::checked(checkout, cancelled, || {
            Ok(match Command::from(&request.action) {
                Command::Config(action) => {
                    let p = remote::preview(checkout, version, &action).map_err(failure)?;
                    (
                        p.evidence(),
                        p.old_url,
                        p.old_push,
                        p.branches,
                        p.refs,
                        None,
                    )
                }
                Command::Track(action) => {
                    let p = upstream::preview(checkout, version, &action).map_err(failure)?;
                    (
                        p.evidence(),
                        None,
                        None,
                        vec![],
                        vec![],
                        Some(GitTrackingPlan {
                            local_oid: Some(p.local_oid),
                            before: p.before.map(Into::into),
                            after: p.after.map(Into::into),
                        }),
                    )
                }
                Command::Forget(remote, merge) => {
                    let p = upstream::forget::preview(checkout, version, remote, merge)
                        .map_err(failure)?;
                    (
                        p.evidence(),
                        None,
                        None,
                        p.branches,
                        vec![],
                        Some(GitTrackingPlan {
                            local_oid: None,
                            before: Some(p.target.into()),
                            after: None,
                        }),
                    )
                }
            })
        })?;
    Ok(Observed::Approved(Approval::Remote(Arc::new(
        GitRemotePlan {
            scope,
            token: Uuid::new_v4().to_string(),
            version: request.version,
            action: request.action,
            evidence,
            old_url,
            old_push,
            branches,
            refs,
            tracking,
        },
    ))))
}
