//! A local catalog holds transport capabilities apart from the Review slot.
//! The planner decides which one can be inspected and which write may follow.
use super::{contact, content, journal, GitOperations, Pin};
use crate::domain::{
    sync::{Branch, Direct, Offers, Upstream},
    wire::*,
    Approval, Catalog, Event, Observed, Reply,
};
use keepdeck_git::{
    checkout::Checkout,
    operation::{
        self,
        remote::{
            connection::{Access, Available, Contact, Direction},
            upstream,
        },
        Operation,
    },
    refs::Reference,
    repo,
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

// One display source per pin. The worktree paths, file stamps, and ref
// listing are consumed by the ordinary snapshot readers.
pub(super) struct Source {
    version: String,
    facts: Result<Facts, GitFailure>,
}

struct Facts {
    head: GitHead,
    upstream: Option<upstream::Target>,
    configuration: u64,
}

pub(super) fn configuration(checkout: &Checkout) -> Result<u64, GitFailure> {
    Available::configuration(checkout).map_err(contact::failure)
}

impl Source {
    pub(super) fn capture(
        checkout: &Checkout,
        snap: &Snapshot,
        head: &GitHead,
        before: Result<u64, GitFailure>,
    ) -> Self {
        let facts = (|| {
            if snap.operation != Some(Operation::None) {
                return Err(GitFailure::Busy);
            }
            let before = before?;
            let upstream = match head {
                GitHead::Branch {
                    branch: GitName::Text(_),
                    ..
                } => upstream::from_snapshot(checkout, snap)
                    .map_err(super::remote::failure)?
                    .map(|current| current.target),
                _ => None,
            };
            if configuration(checkout)? != before {
                return Err(Stale);
            }
            Ok(Facts {
                head: head.clone(),
                upstream,
                configuration: before,
            })
        })();
        Self {
            version: snap.version.clone(),
            facts,
        }
    }
}

impl Facts {
    fn available(&self, checkout: &Checkout, cancelled: &AtomicBool) -> Result<Available, GitFailure> {
        let (branch, head) = match &self.head {
            GitHead::Branch { branch, oid } => (Some(branch), Some(oid)),
            GitHead::Unborn { branch } => (Some(branch), None),
            GitHead::Detached { oid } => (None, Some(oid)),
        };
        if configuration(checkout)? != self.configuration {
            return Err(Stale);
        }
        let available = Available::read(
            checkout,
            branch.and_then(|name| std::str::from_utf8(name.bytes()).ok()),
            cancelled,
        )
        .map_err(contact::failure)?;
        let branch_now = repo::current_branch_with_cancel(checkout.selected(), Some(cancelled))
            .map_err(|_| Stale)?;
        if available.configuration != self.configuration
            || branch_now.as_deref() != branch.map(GitName::bytes)
            || repo::head_commit(checkout.selected())
                .map_err(|_| Stale)?
                .as_ref()
                != head
            || operation::read(checkout).map_err(|_| Stale)? != Operation::None
        {
            return Err(Stale);
        }
        if let Some(upstream) = &self.upstream {
            upstream
                .verify_tip(checkout, cancelled)
                .map_err(|_| Stale)?;
        }
        if configuration(checkout)? != self.configuration {
            return Err(Stale);
        }
        Ok(available)
    }
}

fn read(checkout: &Checkout) -> Result<Snapshot, GitFailure> {
    snapshot::read_for_index(checkout)
        .map_err(|error| super::snapshot::failure(error, GitFailure::Stale))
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
    let source = pin.sync_source.lock().unwrap().clone().ok_or(Stale)?;
    if source.version != version {
        return Err(Stale);
    }
    let facts = source.facts.as_ref().map_err(|error| *error)?;
    let (offers, prepared) = content::checked(checkout, cancelled, || {
        let available = facts.available(checkout, cancelled)?;
        let branch = match &facts.head {
            GitHead::Branch {
                branch: GitName::Text(name),
                oid,
            } => Some(Branch {
                name: name.clone(),
                head: oid.clone(),
                upstream: facts.upstream.as_ref().map(|u| Upstream {
                    remote: u.remote.clone(),
                    reference: u.merge.clone(),
                    tracking: u.reference.clone(),
                    present: u.oid.is_some(),
                }),
                push_remote: available.push_remote,
            }),
            _ => None,
        };
        let mut prepared = Prepared {
            configuration: available.configuration,
            contacts: BTreeMap::new(),
            previous: None,
        };
        let mut choices = Vec::new();
        let mut pushes = Vec::new();
        for contact in available.contacts {
            let (direction, purpose) = match contact.direction() {
                Direction::Fetch => (GitDirection::Fetch, GitContactPurpose::Fetch),
                Direction::Push if branch.is_some() => {
                    (GitDirection::Push, GitContactPurpose::Check)
                }
                Direction::Push => continue,
            };
            let token = id();
            let plan = GitContact {
                purpose,
                scope: scope.clone(),
                version: version.clone(),
                token: token.clone(),
                name: contact.name().to_owned(),
                direction,
                access: match contact.access() {
                    Access::Anonymous => GitAccess::Anonymous,
                    Access::SystemCredentials => GitAccess::SystemCredentials,
                    Access::SshAgent => GitAccess::SshAgent,
                },
                address: contact.address().to_owned(),
            };
            prepared.contacts.insert(token, contact);
            match direction {
                GitDirection::Fetch => choices.push((plan, id())),
                GitDirection::Push => pushes.push(plan),
            }
        }
        let mut offers = Offers::fetch(
            scope,
            version,
            &preferences,
            branch
                .as_ref()
                .and_then(|b| b.upstream.as_ref())
                .map(|u| u.remote.as_str()),
            available.remotes,
            choices.into_iter(),
            id(),
        );
        if let Some(branch) = &branch {
            offers.pull(&preferences, branch, id);
            let source = branch.upstream.as_ref().and_then(|u| {
                offers
                    .options
                    .fetch
                    .iter()
                    .find(|f| f.remote == u.remote)
                    .map(|f| f.address.clone())
            });
            for push in pushes {
                let same = source.as_ref() == Some(&push.address);
                offers.push(&preferences, branch, push, same);
            }
        }
        Ok((offers, prepared))
    })?;
    install_options(pin, &source, prepared, cancelled)?;
    Ok(Observed::SyncOptions(Arc::new(offers)))
}

fn install_options(
    pin: &Pin,
    source: &Arc<Source>,
    prepared: Prepared,
    cancelled: &AtomicBool,
) -> Result<(), GitFailure> {
    // A snapshot can finish while this catalog is reading its local
    // contacts. Keep its source pinned until the matching offers install.
    let current = pin.sync_source.lock().unwrap();
    if !current
        .as_ref()
        .is_some_and(|latest| Arc::ptr_eq(latest, source))
    {
        return Err(Stale);
    }
    install(pin, prepared, cancelled)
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
    direct: Direct,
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
    let update_only = matches!(direct, Direct::Push { publish: false });
    let result = contact::inspect_prepared(
        checkout,
        &current,
        contact,
        cancelled,
        slot,
        journal,
        update_only,
    );
    if cancelled.load(Ordering::Acquire) {
        return Err(RemoteCancelled);
    }
    if read(checkout)?.version != before.version
        || Available::configuration(checkout).map_err(contact::failure)? != held.configuration
    {
        return Err(Stale);
    }
    let result = result?;
    if let Observed::Approved(Approval::Fetch(fetch)) = &result {
        if matches!(direct, Direct::Fetch { more: true })
            && (plan.purpose == GitContactPurpose::Fetch || fetch.tip.is_some())
        {
            held.previous = Some((before, fetch.clone()));
            install(pin, held, cancelled)?;
        }
    }
    Ok(result)
}

pub(super) fn integrate(
    pin: &Pin,
    plan: &GitContact,
    kind: GitIntegrationKind,
    cancelled: &AtomicBool,
    journal: &journal::Journal,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(Revoked)?;
    let GitContactPurpose::Pull { reference } = &plan.purpose else {
        return Err(Stale);
    };
    let held = pin
        .sync
        .lock()
        .unwrap()
        .take_if(|p| {
            p.previous
                .as_ref()
                .is_some_and(|(_, fetch)| fetch.contact == plan.token)
        })
        .ok_or(Stale)?;
    let (before, fetch) = held.previous.ok_or(Stale)?;
    let tip = fetch.tip.as_ref().ok_or(GitFailure::RemoteMissing)?;
    let fresh = read(checkout)?;
    follows(before, &fetch, &fresh)?;
    let version = fresh.version.clone();
    let current = upstream::from_snapshot(checkout, &fresh)
        .map_err(super::remote::failure)?
        .ok_or(Stale)?;
    if current.target.remote != plan.name
        || current.target.merge != *reference
        || current.target.oid.as_ref() != Some(tip)
        || Available::configuration(checkout).map_err(contact::failure)? != held.configuration
    {
        return Err(Stale);
    }
    let request = GitPlanRequest {
        version,
        kind,
        target: tip.clone(),
        reference: Some(current.target.reference),
        rewrite: None,
        mainline: None,
        attempt: 0,
    };
    // follows verified every displaced tip against this contact's pre-fetch snapshot.
    let previous: Vec<_> = fetch
        .changes
        .iter()
        .filter_map(|change| change.old.as_deref())
        .collect();
    let result = super::integration::preview_plan(
        pin,
        plan.scope.clone(),
        request,
        cancelled,
        journal,
        keepdeck_git::operation::plan::Source::Pull {
            previous: &previous,
        },
    )?;
    if Available::configuration(checkout).map_err(contact::failure)? != held.configuration {
        return Err(Stale);
    }
    Ok(result)
}
