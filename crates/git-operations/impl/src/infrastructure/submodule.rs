//! The native checkout pin holds descriptors and one-use download requests.
//! Only the confirmed transfer slot can carry staged objects to a writer.
use super::{
    contact::{self, Slot, Transfer},
    content, GitOperations, Pin, Reply,
};
use crate::domain::{
    wire::{
        GitAccess, GitContact, GitContactPurpose, GitDirection, GitFailure, GitSubmodule,
        GitSubmodulePlan, GitSubmodulePreview, GitSubmoduleRequest, GitSubmoduleState,
    },
    Approval, Catalog, Event, Observed, Preview,
};
use keepdeck_git::{
    checkout::Checkout,
    operation::{
        control::Outcome,
        remote::{connection::Access, submodule as native},
    },
    submodule::{self, State},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use uuid::Uuid;

impl GitOperations {
    pub async fn submodules(
        &self,
        owner: String,
        key: String,
        version: String,
    ) -> Result<Vec<GitSubmodule>, GitFailure> {
        match self
            .request(|ask| Event::Catalog {
                catalog: Catalog::Submodules { version },
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Submodules(list) => Ok(list),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn plan_submodule(
        &self,
        owner: String,
        key: String,
        request: GitSubmoduleRequest,
    ) -> Result<GitSubmodulePreview, GitFailure> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Submodule(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Contact(plan) => Ok(GitSubmodulePreview::Contact(plan)),
            Observed::Approved(Approval::Submodule(plan)) => Ok(GitSubmodulePreview::Local(plan)),
            _ => Err(GitFailure::Unavailable),
        }
    }
}

pub(super) fn read(pin: &Pin, version: &str, cancelled: &AtomicBool) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    content::checked(checkout, cancelled, || {
        let list = submodule::list(checkout, version, cancelled).map_err(|e| match e {
            submodule::Error::Cancelled | submodule::Error::Changed => GitFailure::Stale,
            submodule::Error::Limit => GitFailure::IndexTooLarge,
            submodule::Error::Unsupported => GitFailure::OperationUnsupported,
            submodule::Error::Unavailable => GitFailure::Unavailable,
        })?;
        Ok(Observed::Submodules(
            list.into_iter()
                .map(|m| GitSubmodule {
                    path: m.path.into(),
                    index: m.index,
                    head: m.head,
                    state: match m.state {
                        State::Unknown => GitSubmoduleState::Unknown,
                        State::Uninitialized => GitSubmoduleState::Uninitialized,
                        State::Checkout {
                            oid,
                            staged,
                            unstaged,
                            untracked,
                            conflicted,
                            nested_unchecked,
                            absorbed,
                        } => GitSubmoduleState::Checkout {
                            oid,
                            staged,
                            unstaged,
                            untracked,
                            conflicted,
                            nested: nested_unchecked,
                            absorbed,
                        },
                    },
                })
                .collect(),
        ))
    })
}

fn failure(error: native::Error) -> GitFailure {
    use native::Error::*;
    match error {
        Unsupported => GitFailure::OperationUnsupported,
        Changed => GitFailure::Stale,
        Dirty => GitFailure::OperationDirty,
        Busy => GitFailure::Busy,
        Missing => GitFailure::RemoteMissing,
        Unavailable => GitFailure::Unavailable,
        Transport(error) => contact::failure(error),
    }
}

pub(super) enum Held {
    Local(Box<native::Plan>),
    Download(Box<native::Download>, GitSubmodulePlan),
}

fn take(pin: &Pin, token: &str) -> Result<Held, GitFailure> {
    pin.submodule
        .lock()
        .unwrap()
        .take_if(|(t, _)| t == token)
        .map(|(_, value)| value)
        .ok_or(GitFailure::Stale)
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    r: GitSubmoduleRequest,
    cancelled: &AtomicBool,
) -> Reply {
    let c = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let selection = native::Selection {
        path: r.path.as_bytes().to_vec(),
        index: r.index.clone(),
        current: r.current.clone(),
    };
    let token = Uuid::new_v4().to_string();
    let mut plan = GitSubmodulePlan {
        scope: scope.clone(),
        token: token.clone(),
        version: r.version.clone(),
        path: r.path.clone(),
        index: r.index,
        current: r.current,
        address: None,
        contact: None,
    };
    let (observed, held) = content::checked(c, cancelled, || {
        if selection.current.is_some() {
            match native::preview(c, &r.version, selection.clone()) {
                Ok(local) => {
                    return Ok((
                        Observed::Approved(Approval::Submodule(Arc::new(plan))),
                        Held::Local(Box::new(local)),
                    ))
                }
                Err(native::Error::Missing) => (),
                Err(e) => return Err(failure(e)),
            }
        }
        let access = r.access.map(|a| match a {
            GitAccess::Anonymous => Access::Anonymous,
            GitAccess::SystemCredentials => Access::SystemCredentials,
            GitAccess::SshAgent => Access::SshAgent,
        });
        let download = native::contact(c, &r.version, selection, access).map_err(failure)?;
        let (address, access) = download.endpoint();
        let contact = GitContact {
            purpose: GitContactPurpose::Submodule,
            scope,
            version: r.version,
            token: token.clone(),
            name: r.path,
            direction: GitDirection::Fetch,
            access: match access {
                Access::Anonymous => GitAccess::Anonymous,
                Access::SystemCredentials => GitAccess::SystemCredentials,
                Access::SshAgent => GitAccess::SshAgent,
            },
            address: address.to_owned(),
        };
        plan.address = Some(address.to_owned());
        plan.contact = Some(token.clone());
        plan.token = Uuid::new_v4().to_string();
        Ok((
            Observed::Contact(Arc::new(contact)),
            Held::Download(Box::new(download), plan),
        ))
    })?;
    let mut pending = pin.submodule.lock().unwrap();
    if cancelled.load(Ordering::Acquire) {
        return Err(GitFailure::Stale);
    }
    *pending = Some((token, held));
    Ok(observed)
}

pub(super) fn inspect(pin: &Pin, token: &str, cancelled: &AtomicBool, slot: Slot) -> Reply {
    let c = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let Held::Download(download, plan) = take(pin, token)? else {
        return Err(GitFailure::Stale);
    };
    let ready = content::checked(c, cancelled, || {
        download.fetch(c, cancelled).map_err(failure)
    })?;
    *slot.lock().unwrap() = Some((plan.token.clone(), Transfer::Submodule(Box::new(ready))));
    Ok(Observed::Approved(Approval::Submodule(Arc::new(plan))))
}

pub(super) enum Ready {
    Local(Box<native::Plan>),
    Download(Box<native::Prepared>),
}

impl Ready {
    pub(super) fn take(
        pin: &Pin,
        plan: &GitSubmodulePlan,
        slot: Option<Slot>,
    ) -> Result<Self, GitFailure> {
        if plan.contact.is_some() {
            let Transfer::Submodule(ready) =
                super::conflict_action::take_transfer(slot, &plan.token)?
            else {
                return Err(GitFailure::Stale);
            };
            Ok(Self::Download(ready))
        } else {
            let Held::Local(ready) = take(pin, &plan.token)? else {
                return Err(GitFailure::Stale);
            };
            Ok(Self::Local(ready))
        }
    }

    pub(super) fn checkout(&self) -> Option<&Checkout> {
        match self {
            Self::Local(plan) => Some(plan.checkout()),
            Self::Download(ready) => ready.checkout(),
        }
    }

    pub(super) fn publish(self, c: &Checkout) -> Result<Outcome, GitFailure> {
        match self {
            Self::Local(plan) => plan.publish(c),
            Self::Download(ready) => ready.publish(c),
        }
        .map_err(failure)
    }
}
