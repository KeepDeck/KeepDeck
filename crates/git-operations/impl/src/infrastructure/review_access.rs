//! Borrow the existing selection, without binding or changing it. The machine
//! admits the request. Synchronous revocation shares a lock with final use.
use super::{Event, GitFailure, GitOperations, GitTarget, Observed, Pin, Roots};
use keepdeck_git::checkout::Checkout;
use keepdeck_lifecycle_api::LiveRoots;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

#[derive(Default)]
struct Current {
    owner: Option<String>,
    selected: Option<(String, Weak<Pin>)>,
}

#[derive(Clone, Default)]
pub(super) struct Registry(Arc<Mutex<Current>>);

impl Registry {
    pub(super) fn bind(&self, owner: String) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        current.owner = Some(owner);
        current.selected = None;
    }

    pub(super) fn revoke(&self, owner: Option<&str>) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if owner.is_none() || current.owner.as_deref() == owner {
            *current = Current::default();
        }
    }

    pub(super) fn select(&self, key: String, pin: &Arc<Pin>) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).selected =
            Some((key, Arc::downgrade(pin)));
    }

    pub(super) fn release(&self, key: &str) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        current.selected.take_if(|(active, _)| active == key);
    }
}

pub struct ReviewAccess {
    registry: Registry,
    owner: String,
    key: String,
    target: GitTarget,
    requested: String,
    generation: u64,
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
        (held.owner.as_ref() == Some(&self.owner) && key == &self.key && pin.strong_count() != 0)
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
        if live.generation != self.generation || live.cwd != self.requested {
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
        drop(self.current()?);
        Some(checkout)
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
            requested: roots.resolve(&target).ok_or(GitFailure::Revoked)?.cwd.clone(),
            registry: self.reviews.clone(),
            owner,
            key,
            target,
            generation,
        };
        access
            .hold(&roots.live)
            .ok_or(GitFailure::Revoked)?;
        Ok(access)
    }
}
