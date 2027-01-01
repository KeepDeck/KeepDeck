//! Borrow the existing selection, without binding or changing it. The machine
//! admits the request. Synchronous revocation shares a lock with final use.
mod recorded;
pub use recorded::RecordedRound;

use super::review::{ReviewFile, Selection};
use super::{Event, GitFailure, GitOperations, GitTarget, Observed, Pin, Roots};
use keepdeck_fsm_runtime::supervised;
use keepdeck_git::checkout::Checkout;
use keepdeck_git::compare::shelf::Shared;
use keepdeck_lifecycle_api::{LiveDirectory, LiveRoots};
use std::sync::{atomic::AtomicBool, Arc, Mutex, MutexGuard, Weak};

#[derive(Default)]
struct Current {
    owner: Option<String>,
    selected: Option<(String, Weak<Pin>)>,
    recorded: Option<recorded::Open>,
    reading: recorded::Read,
}

#[derive(Clone, Default)]
pub(super) struct Registry(Arc<Mutex<Current>>, Arc<Shared>);

impl Registry {
    pub(super) fn bind(&self, owner: String) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *current = Current { owner: Some(owner), ..Current::default() };
    }

    pub(super) fn revoke(&self, owner: Option<&str>) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if owner.is_none() || current.owner.as_deref() == owner {
            *current = Current::default();
        }
    }

    pub(super) fn select(&self, key: String, pin: &Arc<Pin>) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        current.selected = Some((key, Arc::downgrade(pin)));
        current.recorded = None;
        current.reading = recorded::Read::default();
    }

    pub(super) fn release(&self, key: &str) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if current.selected.take_if(|(active, _)| active == key).is_some() {
            current.recorded = None;
            current.reading = recorded::Read::default();
        }
    }
}

/// The directory the scope was opened at. A linked checkout is live through
/// its source folder, but is not that folder.
fn requested<'a>(target: &'a GitTarget, live: &'a LiveDirectory) -> &'a str {
    target.linked.as_ref().map_or(&live.cwd, |linked| &linked.path)
}

#[derive(Clone)]
pub struct ReviewAccess {
    registry: Registry,
    owner: String,
    key: String,
    target: GitTarget,
    requested: String,
    generation: u64,
    recorded: Option<String>,
}

pub struct Held<'a> {
    _held: MutexGuard<'a, Current>,
}

impl ReviewAccess {
    pub fn target(&self) -> &GitTarget {
        &self.target
    }

    fn current(&self) -> Option<MutexGuard<'_, Current>> {
        let held = self.registry.0.lock().ok()?;
        let (key, pin) = held.selected.as_ref()?;
        (held.owner.as_ref() == Some(&self.owner)
            && key == &self.key
            && pin.strong_count() != 0
            && self.recorded.as_deref().is_none_or(|id| held.has_recorded(id)))
            .then_some(held)
    }

    /// Take under the caller's live lifecycle publication, only for the
    /// synchronous authority step. Never hold while awaiting a disk read.
    pub fn hold(&self, live: &LiveRoots) -> Option<Held<'_>> {
        let roots = Roots {
            version: 0,
            live: live.clone(),
        };
        let live = roots.resolve(&self.target)?;
        if live.generation != self.generation || requested(&self.target, live) != self.requested {
            return None;
        }
        Some(Held {
            _held: self.current()?,
        })
    }

    /// On a blocking worker, outside any guard. Never reopen a replacement
    /// at the same path under the original scope.
    pub fn checkout(&self) -> Option<Checkout> {
        let pin = self.current()?.selected.as_ref()?.1.upgrade()?;
        let original = pin.checkout.get()?;
        original.verify().ok()?;
        // Keep checking the user's path even after the initial pin check.
        let checkout = Checkout::open(self.requested.as_ref()).ok()?;
        if checkout.selected() != original.selected() {
            return None;
        }
        original.verify().ok()?;
        pin.registered().ok()?;
        drop(self.current()?);
        Some(checkout)
    }

    /// Open a selection in the checkout borrowed above. Files that the page
    /// has listed come from that list, without comparing the commits again.
    /// Whatever that list cannot vouch for is opened in full.
    pub fn open(
        &self,
        checkout: &Checkout,
        selection: &Selection,
        cancel: &AtomicBool,
    ) -> Result<ReviewFile, GitFailure> {
        let pin = self
            .current()
            .and_then(|held| held.selected.as_ref()?.1.upgrade())
            .ok_or(GitFailure::Revoked)?;
        let table = pin.listed.lock().unwrap().upgrade();
        // A read must not keep a released checkout open.
        drop(pin);
        if let Some(table) = table {
            if let Some(file) = ReviewFile::listed(checkout, &table, selection, cancel) {
                return Ok(file);
            }
        }
        let fresh = self.checkout().ok_or(GitFailure::Revoked)?;
        ReviewFile::open(fresh, selection.clone(), cancel)
    }
}

impl GitOperations {
    pub async fn review_access(
        &self,
        owner: String,
        key: String,
    ) -> Result<ReviewAccess, GitFailure> {
        let reply = self
            .request(|ask| Event::Review {
                ask,
                owner: owner.clone(),
                key: key.clone(),
                roots: (self.latest)(),
            })
            .await?;
        let Observed::Review(target, generation) = reply else {
            return Err(GitFailure::Unavailable);
        };
        let roots = (self.latest)();
        let access = ReviewAccess {
            requested: requested(&target, roots.resolve(&target).ok_or(GitFailure::Revoked)?).to_owned(),
            registry: self.reviews.clone(),
            owner,
            key,
            target,
            generation,
            recorded: None,
        };
        // Callers take access again once their own read is over, before they
        // show it. A registration lost meanwhile has to refuse them here.
        let pin = access.current().and_then(|held| held.selected.as_ref()?.1.upgrade());
        let pin = pin.ok_or(GitFailure::Revoked)?;
        supervised(move || Ok(pin.registered()))
            .await
            .unwrap_or(Err(GitFailure::Unavailable))?;
        access
            .hold(&roots.live)
            .ok_or(GitFailure::Revoked)?;
        Ok(access)
    }
}
