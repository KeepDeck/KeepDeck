//! Only the native checkout pin retains the approved transport and agent identity.
use super::{content, GitOperations, Pin, Reply};
use crate::domain::{
    wire::{
        GitAccess, GitAdvertisement, GitContact, GitContactPurpose, GitContactRequest,
        GitDirection, GitFailure, GitFetchPlan, GitInspection, GitPlanEntry, GitPushHistory,
        GitPushMode, GitPushPlan, GitTrackingChange,
    },
    Approval, Event, Observed, Preview,
};
use keepdeck_git::operation::remote::connection::{fetch, push, Access, Contact, Direction, Error};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

impl GitOperations {
    pub async fn plan_contact(
        &self,
        owner: String,
        key: String,
        request: GitContactRequest,
    ) -> Result<Arc<GitContact>, GitFailure> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Contact(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Contact(plan) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn inspect_contact(
        &self,
        owner: String,
        key: String,
        token: String,
    ) -> Result<GitInspection, GitFailure> {
        match self
            .request(|ask| Event::InspectContact {
                ask,
                owner,
                key,
                token,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::PushChecked(result) => Ok(GitInspection::Checked(result)),
            Observed::Advertisement(result) => Ok(GitInspection::Advertisement(result)),
            Observed::Approved(Approval::Push(plan)) => Ok(GitInspection::Push(plan)),
            Observed::Approved(Approval::Submodule(plan)) => Ok(GitInspection::Submodule(plan)),
            Observed::Approved(Approval::Fetch(plan)) => Ok(GitInspection::Fetch(plan)),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub fn cancel_contact(&self, owner: String, key: String, token: String) {
        self.requests
            .send(Event::CancelContact { owner, key, token });
    }
}

pub(super) fn failure(error: Error) -> GitFailure {
    match error {
        Error::Changed => GitFailure::Stale,
        Error::Unsupported => GitFailure::RemoteUnsupported,
        Error::PruneHead => GitFailure::RemotePruneHead,
        Error::Credentials => GitFailure::RemoteCredentials,
        Error::Cancelled => GitFailure::RemoteCancelled,
        Error::Limit => GitFailure::RemoteTooLarge,
        Error::Timeout => GitFailure::RemoteTimeout,
        Error::Unavailable => GitFailure::Unavailable,
        Error::Failed => GitFailure::RemoteFailed,
    }
}

pub(super) struct Prepared {
    token: String,
    contact: Contact,
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: GitContactRequest,
    journal: &super::journal::Journal,
    cancelled: &AtomicBool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    if !request.purpose.allows(request.direction) {
        return Err(GitFailure::RemoteUnsupported);
    }
    let direction = match request.direction {
        GitDirection::Fetch => Direction::Fetch,
        GitDirection::Push => Direction::Push,
    };
    let access = match request.access {
        GitAccess::Anonymous => Access::Anonymous,
        GitAccess::SystemCredentials => Access::SystemCredentials,
        GitAccess::SshAgent => Access::SshAgent,
    };
    let contact = content::checked(checkout, cancelled, || {
        Contact::plan_with_cancel(checkout, &request.name, direction, access, cancelled)
            .map_err(failure)
    })?;
    if let GitContactPurpose::PublishBranch {
        force: Some(lease), ..
    } = &request.purpose
    {
        if lease.destination != contact.evidence() {
            return Err(GitFailure::Stale);
        }
    }
    if let GitContactPurpose::ReconcilePush { id } = &request.purpose {
        journal
            .push_for(checkout, id, &request.name, &contact.evidence())
            .map_err(|_| GitFailure::Stale)?;
    }
    let token = uuid::Uuid::new_v4().to_string();
    let plan = GitContact {
        purpose: request.purpose,
        scope,
        token: token.clone(),
        version: request.version,
        name: request.name,
        direction: request.direction,
        access: request.access,
        address: contact.address().to_owned(),
    };
    let mut slot = pin.contact.lock().unwrap();
    if cancelled.load(Ordering::Acquire) {
        return Err(GitFailure::Stale);
    }
    *slot = Some(Prepared { token, contact });
    Ok(Observed::Contact(Arc::new(plan)))
}

pub(super) fn push_failure(error: push::Error) -> GitFailure {
    match error {
        push::Error::Contact(e) => failure(e),
        push::Error::AlreadyCurrent => GitFailure::RemoteAlreadyCurrent,
        push::Error::Missing => GitFailure::RemoteMissing,
        push::Error::Mismatch => GitFailure::RemoteMismatch,
        push::Error::Hooks => GitFailure::PushHooks,
        push::Error::Signing => GitFailure::PushSigning,
    }
}

// One slot per inspection isolates late replies and temporary objects.
pub(super) enum Transfer {
    Fetch(fetch::Prepared),
    Submodule(Box<keepdeck_git::operation::remote::submodule::Prepared>),
    Push(push::Prepared),
}
pub(super) type Slot = Arc<Mutex<Option<(String, Transfer)>>>;

pub(super) fn inspect(
    pin: &Pin,
    plan: &GitContact,
    cancelled: &AtomicBool,
    slot: Slot,
    journal: &super::journal::Journal,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    if plan.purpose == GitContactPurpose::Submodule {
        return super::submodule::inspect(pin, &plan.token, cancelled, slot);
    }
    let prepared = pin
        .contact
        .lock()
        .unwrap()
        .take_if(|p| p.token == plan.token)
        .ok_or(GitFailure::Stale)?;
    inspect_prepared(
        checkout,
        plan,
        prepared.contact,
        cancelled,
        slot,
        journal,
        false,
    )
}

pub(super) fn inspect_prepared(
    checkout: &keepdeck_git::checkout::Checkout,
    plan: &GitContact,
    contact: Contact,
    cancelled: &AtomicBool,
    slot: Slot,
    journal: &super::journal::Journal,
    update_only: bool,
) -> Reply {
    // No index or tree content is sent. Contact revalidates the effective
    // destination and credentials on both sides of the read.
    if let GitContactPurpose::ReconcilePush { id } = &plan.purpose {
        let evidence = contact.evidence();
        let lookup = || {
            journal
                .push_for(checkout, id, &plan.name, &evidence)
                .map_err(|_| GitFailure::Stale)
        };
        lookup()?;
        let tips = content::checked(checkout, cancelled, || {
            contact.inspect(checkout, cancelled).map_err(failure)
        })?;
        let record = lookup()?;
        let crate::domain::journal::Operation::Push { reference, .. } = &record.operation else {
            return Err(GitFailure::Stale);
        };
        let observed = tips.get(reference.as_ref()).cloned();
        let observation = record
            .observe_push(observed.as_deref())
            .ok_or(GitFailure::Stale)?;
        return Ok(Observed::PushChecked(crate::domain::wire::GitPushCheck {
            id: id.clone(),
            version: plan.version.clone(),
            scope: plan.scope.clone(),
            observation,
            observed,
        }));
    }
    if let GitContactPurpose::PublishBranch {
        branch,
        oid,
        reference,
        force,
    } = &plan.purpose
    {
        let destination = contact.evidence();
        let intent = match force {
            Some(lease) if lease.destination == destination => push::Intent::Force {
                expected: &lease.expected,
            },
            Some(_) => return Err(GitFailure::Stale),
            None if update_only => push::Intent::Update,
            None => push::Intent::Normal,
        };
        let request = push::Branch {
            version: &plan.version,
            branch,
            oid,
            merge: reference,
            intent,
        };
        let comparison = content::checked(checkout, cancelled, || {
            contact
                .prepare_branch(checkout, request, cancelled)
                .map_err(|error| match error {
                    push::BranchError::NeedFetch(_) => GitFailure::PushNeedsFetch,
                    push::BranchError::Push(err) => push_failure(err),
                })
        })?;
        let mode = match (&comparison.prepared, force) {
            (None, _) => GitPushMode::Diverged,
            (Some(_), Some(_)) => GitPushMode::Force,
            (Some(_), None) => GitPushMode::Normal,
        };
        let token = uuid::Uuid::new_v4().to_string();
        let history = comparison.history;
        let entries = |rows: Vec<keepdeck_git::operation::plan::Entry>| {
            rows.into_iter()
                .map(|e| GitPlanEntry {
                    oid: e.oid,
                    subject: e.subject,
                })
                .collect()
        };
        let approval = GitPushPlan {
            scope: plan.scope.clone(),
            version: plan.version.clone(),
            name: plan.name.clone(),
            reference: reference.clone(),
            before: history.before,
            after: Some(oid.clone()),
            contact: plan.token.clone(),
            history: Some(GitPushHistory {
                branch: branch.clone(),
                mode,
                outgoing: entries(history.outgoing),
                lost: entries(history.lost),
                outgoing_total: history.outgoing_total,
                lost_total: history.lost_total,
                destination,
            }),
            token: token.clone(),
        };
        *slot.lock().unwrap() = comparison
            .prepared
            .map(|send| (token, Transfer::Push(send)));
        return Ok(Observed::Approved(Approval::Push(Arc::new(approval))));
    }
    if plan.direction == GitDirection::Push && plan.purpose != GitContactPurpose::Check {
        let send = content::checked(checkout, cancelled, || {
            match &plan.purpose {
                GitContactPurpose::PublishTag { name, oid } => contact.prepare_tag(
                    checkout,
                    &plan.version,
                    name,
                    oid,
                    push::TagAction::Publish,
                    cancelled,
                ),
                GitContactPurpose::DeleteTag { name, oid } => contact.prepare_tag(
                    checkout,
                    &plan.version,
                    name,
                    oid,
                    push::TagAction::Delete,
                    cancelled,
                ),
                GitContactPurpose::DeleteBranch { reference, oid } => contact
                    .prepare_branch_delete(checkout, &plan.version, reference, oid, cancelled),
                _ => return Err(GitFailure::RemoteUnsupported),
            }
            .map_err(push_failure)
        })?;
        let receipt = send.receipt();
        let approval = GitPushPlan {
            scope: plan.scope.clone(),
            version: plan.version.clone(),
            token: uuid::Uuid::new_v4().to_string(),
            name: plan.name.clone(),
            reference: receipt.reference,
            history: None,
            before: receipt.before,
            after: receipt.after,
            contact: plan.token.clone(),
        };
        *slot.lock().unwrap() = Some((approval.token.clone(), Transfer::Push(send)));
        return Ok(Observed::Approved(Approval::Push(Arc::new(approval))));
    }
    if plan.purpose != GitContactPurpose::Check {
        let prune = plan.purpose == GitContactPurpose::Prune;
        let download = content::checked(checkout, cancelled, || {
            contact.fetch(checkout, prune, cancelled).map_err(failure)
        })?;
        let plan = GitFetchPlan {
            scope: plan.scope.clone(),
            version: plan.version.clone(),
            token: uuid::Uuid::new_v4().to_string(),
            name: plan.name.clone(),
            heads: download.heads() as u32,
            tip: match &plan.purpose {
                GitContactPurpose::Pull { reference } => download.incoming().get(reference).cloned(),
                _ => None,
            },
            prune,
            changes: download
                .changes()
                .iter()
                .map(|change| GitTrackingChange {
                    reference: change.reference.clone(),
                    old: change.old.clone(),
                    new: change.new.clone(),
                })
                .collect(),
            contact: plan.token.clone(),
        };
        if !plan.changes.is_empty() {
            *slot.lock().unwrap() = Some((plan.token.clone(), Transfer::Fetch(download)));
        }
        return Ok(Observed::Approved(Approval::Fetch(Arc::new(plan))));
    }
    let tips = content::checked(checkout, cancelled, || {
        contact.inspect(checkout, cancelled).map_err(failure)
    })?;
    let branches = tips
        .keys()
        .filter(|name| name.starts_with("refs/heads/"))
        .count();
    Ok(Observed::Advertisement(GitAdvertisement {
        scope: plan.scope.clone(),
        version: plan.version.clone(),
        branches: branches as u32,
        tags: (tips.len() - branches) as u32,
    }))
}
