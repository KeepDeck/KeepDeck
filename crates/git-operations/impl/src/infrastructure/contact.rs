//! Only the native checkout pin retains the approved transport and agent identity.
use super::{content, GitOperations, Pin, Reply};
use crate::domain::{
    wire::{
        GitAccess, GitAdvertisement, GitContact, GitContactPurpose, GitContactRequest,
        GitDirection, GitFailure, GitFetchPlan, GitInspection, GitTrackingChange,
    },
    Approval, Event, Observed, Preview,
};
use keepdeck_git::operation::remote::connection::{fetch, Access, Contact, Direction, Error};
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
            Observed::Advertisement(result) => Ok(GitInspection::Advertisement(result)),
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
    cancelled: &AtomicBool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    if request.direction == GitDirection::Push && request.purpose != GitContactPurpose::Check {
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
        Contact::plan(checkout, &request.name, direction, access).map_err(failure)
    })?;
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

// Each download gets its own slot. A late worker can never replace the
// objects for a newer plan, even when both refer to the same destination.
pub(super) type Download = Arc<Mutex<Option<(String, fetch::Prepared)>>>;

pub(super) fn inspect(
    pin: &Pin,
    plan: &GitContact,
    cancelled: &AtomicBool,
    slot: Download,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let prepared = pin
        .contact
        .lock()
        .unwrap()
        .take_if(|p| p.token == plan.token)
        .ok_or(GitFailure::Stale)?;
    // No index or tree content is sent. Contact revalidates the effective
    // destination and credentials on both sides of the read.
    if plan.purpose != GitContactPurpose::Check {
        let prune = plan.purpose == GitContactPurpose::Prune;
        let download = content::checked(checkout, cancelled, || {
            prepared
                .contact
                .fetch(checkout, prune, cancelled)
                .map_err(failure)
        })?;
        let plan = GitFetchPlan {
            scope: plan.scope.clone(),
            version: plan.version.clone(),
            token: uuid::Uuid::new_v4().to_string(),
            name: plan.name.clone(),
            heads: download.heads() as u32,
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
            *slot.lock().unwrap() = Some((plan.token.clone(), download));
        }
        return Ok(Observed::Approved(Approval::Fetch(Arc::new(plan))));
    }
    let tips = content::checked(checkout, cancelled, || {
        prepared
            .contact
            .inspect(checkout, cancelled)
            .map_err(failure)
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
