//! A local catalog holds transport capabilities apart from the Review slot.
//! The planner decides which one can be inspected and which write may follow.
use super::{contact, content, journal, GitOperations, Pin};
use crate::domain::{sync::Offers, wire::*, Approval, Catalog, Event, Observed, Reply};
use keepdeck_git::{
    checkout::Checkout,
    operation::remote::{
        connection::{Access, Available, Contact, Direction},
        upstream,
    },
    refs::Reference,
    snapshot::{self, Snapshot},
};
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use uuid::Uuid;
use GitFailure::{RemoteCancelled, Revoked, Stale, Unavailable};

#[cfg(test)]
mod tests;

impl GitOperations {
    pub async fn sync_options(
        &self,
        owner: String,
        key: String,
        version: String,
        preferences: GitSyncPreferences,
        attempt: u64,
    ) -> Result<GitSyncOptions, GitFailure> {
        match self
            .request(|ask| Event::Catalog {
                catalog: Catalog::Sync {
                    version,
                    preferences,
                    attempt,
                },
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::SyncOptions(offers) => Ok(offers.options.clone()),
            _ => Err(Unavailable),
        }
    }

    pub async fn start_sync(
        &self,
        owner: String,
        key: String,
        version: String,
        intent_id: String,
        receipt_id: String,
    ) -> Result<GitSyncResult, GitFailure> {
        if !journal::valid_id(&receipt_id) {
            return Err(GitFailure::IndexJournal);
        }
        match self
            .request(|ask| Event::StartSync {
                ask,
                owner,
                key,
                version,
                intent_id,
                receipt_id,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Synced(result) => Ok(result),
            _ => Err(Unavailable),
        }
    }

    pub fn cancel_sync(&self, owner: String, key: String, intent_id: String) {
        self.requests.send(Event::CancelSync {
            owner,
            key,
            intent_id,
        });
    }
}

pub(super) struct Prepared {
    configuration: u64,
    contacts: BTreeMap<String, Contact>,
    previous: Option<(Snapshot, Arc<GitFetchPlan>)>,
}

fn read(checkout: &Checkout) -> Result<Snapshot, GitFailure> {
    snapshot::read_for_index(checkout).map_err(|error| match error {
        snapshot::SnapshotError::Changed => Stale,
        snapshot::SnapshotError::Unavailable => Unavailable,
    })
}

fn id() -> String {
    Uuid::new_v4().to_string()
}

fn install(pin: &Pin, prepared: Prepared, cancelled: &AtomicBool) -> Result<(), GitFailure> {
    let mut slot = pin.sync.lock().unwrap();
    if cancelled.load(Ordering::Acquire) {
        return Err(RemoteCancelled);
    }
    *slot = Some(prepared);
    Ok(())
}

pub(super) fn options(
    pin: &Pin,
    scope: String,
    version: String,
    preferences: GitSyncPreferences,
    cancelled: &AtomicBool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(Revoked)?;
    content::checked(checkout, cancelled, || {
        let snap = read(checkout)?;
        if snap.version != version {
            return Err(Stale);
        }
        let branch = snap
            .status
            .branch
            .as_deref()
            .and_then(|b| std::str::from_utf8(b).ok());
        let available = Available::read(checkout, branch, cancelled).map_err(contact::failure)?;
        let upstream = if branch.is_some()
            && snap.status.oid.is_some()
            && snap.operation == Some(keepdeck_git::operation::Operation::None)
        {
            upstream::from_snapshot(checkout, snap).map_err(super::remote::failure)?
        } else {
            None
        };
        let mut prepared = Prepared {
            configuration: available.configuration,
            contacts: BTreeMap::new(),
            previous: None,
        };
        let mut choices = Vec::new();
        for contact in available.contacts {
            if contact.direction() != Direction::Fetch {
                continue;
            }
            let token = id();
            let plan = GitContact {
                purpose: GitContactPurpose::Fetch,
                scope: scope.clone(),
                version: version.clone(),
                token: token.clone(),
                name: contact.name().to_owned(),
                direction: GitDirection::Fetch,
                access: match contact.access() {
                    Access::Anonymous => GitAccess::Anonymous,
                    Access::SystemCredentials => GitAccess::SystemCredentials,
                    Access::SshAgent => GitAccess::SshAgent,
                },
                address: contact.address().to_owned(),
            };
            prepared.contacts.insert(token, contact);
            choices.push((plan, id()));
        }
        let offers = Offers::fetch(
            scope,
            version,
            &preferences,
            upstream.as_ref().map(|u| u.target.remote.as_str()),
            available.remotes,
            choices.into_iter(),
            id(),
        );
        install(pin, prepared, cancelled)?;
        Ok(Observed::SyncOptions(Arc::new(offers)))
    })
}

// A previous Fetch may advance only the announced tracking refs (and the
// divergence derived from them). A refreshed version alone is insufficient.
fn follows(mut before: Snapshot, plan: &GitFetchPlan, now: &Snapshot) -> Result<(), GitFailure> {
    let refs = before.refs.as_mut().ok_or(Stale)?;
    let mut expected: BTreeMap<_, _> = refs.drain(..).map(|r| (r.name.clone(), r)).collect();
    for change in &plan.changes {
        let oid = change.new.as_ref().ok_or(Stale)?;
        let name = change.reference.as_bytes().to_vec();
        let old = expected.insert(
            name.clone(),
            Reference {
                name,
                oid: oid.clone(),
                commit: Some(oid.clone()),
                symbolic: None,
                tag_date: None,
                upstream: None,
            },
        );
        if old.map(|r| r.oid) != change.old {
            return Err(Stale);
        }
    }
    // A symbolic remote HEAD follows its direct tracking target.
    let aliases: Vec<_> = expected
        .values()
        .filter_map(|r| {
            let target = expected.get(r.symbolic.as_ref()?)?;
            Some((r.name.clone(), target.oid.clone(), target.commit.clone()))
        })
        .collect();
    for (name, oid, commit) in aliases {
        let row = expected.get_mut(&name).ok_or(Stale)?;
        row.oid = oid;
        row.commit = commit;
    }
    refs.extend(expected.into_values());
    before.version.clone_from(&now.version);
    before.graph_version.clone_from(&now.graph_version);
    before.status.ahead = now.status.ahead;
    before.status.behind = now.status.behind;
    if &before == now {
        Ok(())
    } else {
        Err(Stale)
    }
}

pub(super) fn inspect(
    pin: &Pin,
    plan: &GitContact,
    cancelled: &AtomicBool,
    slot: contact::Slot,
    journal: &journal::Journal,
    more: bool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(Revoked)?;
    let mut held = pin
        .sync
        .lock()
        .unwrap()
        .take_if(|p| p.contacts.contains_key(&plan.token))
        .ok_or(Stale)?;
    let contact = held.contacts.remove(&plan.token).ok_or(Stale)?;
    let before = read(checkout)?;
    match held.previous.take() {
        Some((old, fetch)) => follows(old, &fetch, &before)?,
        None if before.version != plan.version => return Err(Stale),
        None => (),
    }
    if Available::configuration(checkout).map_err(contact::failure)? != held.configuration {
        return Err(Stale);
    }
    let mut current = plan.clone();
    current.version.clone_from(&before.version);
    let result = contact::inspect_prepared(checkout, &current, contact, cancelled, slot, journal)?;
    if cancelled.load(Ordering::Acquire) {
        return Err(RemoteCancelled);
    }
    if read(checkout)?.version != before.version
        || Available::configuration(checkout).map_err(contact::failure)? != held.configuration
    {
        return Err(Stale);
    }
    if let Observed::Approved(Approval::Fetch(fetch)) = &result {
        if more {
            held.previous = Some((before, fetch.clone()));
            install(pin, held, cancelled)?;
        }
    }
    Ok(result)
}
