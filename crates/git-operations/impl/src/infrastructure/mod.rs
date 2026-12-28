//! One local service per host. Only its handler holds directory descriptors.
//! A late open cannot overwrite the descriptor of a newer selection.

use crate::domain::wire::{GitFailure, GitHead, GitTarget};
use crate::domain::{update, work, Effect, Event, Observed, Reply, Roots, State};
use keepdeck_fsm_runtime::request::{PendingReplies, Requester, Response};
use keepdeck_fsm_runtime::{supervised, Effects, Events, Runtime};
use keepdeck_git::{checkout::Checkout, repo};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use uuid::Uuid;

type Source = Arc<dyn Fn() -> Roots + Send + Sync>;

#[derive(Clone)]
pub struct GitOperations {
    requests: Requester<State, Event, u64, Reply>,
    latest: Source,
}

impl GitOperations {
    /// The link also supplies a fresh snapshot at admission and completion
    /// so a delayed watch task cannot extend a directory's lifetime.
    pub fn start(latest: impl Fn() -> Roots + Send + Sync + 'static) -> Self {
        let latest: Source = Arc::new(latest);
        let pending = PendingReplies::default();
        let handler = Handler {
            latest: latest.clone(),
            pending: pending.clone(),
            pin: None,
        };
        let machine = Runtime::start(State::new(latest()), update, work, handler);
        Self {
            requests: Requester::new(machine, pending, |id| id),
            latest,
        }
    }

    pub fn refresh(&self, roots: Roots) -> bool {
        self.requests.send(Event::Roots(roots))
    }

    pub fn bind(&self) -> Result<String, GitFailure> {
        let owner = Uuid::new_v4().to_string();
        self.requests
            .send(Event::Bound(owner.clone()))
            .then_some(owner)
            .ok_or(GitFailure::Unavailable)
    }

    pub fn revoke(&self, owner: String) {
        self.requests.send(Event::Revoke(Some(owner)));
    }

    pub fn page_gone(&self) {
        self.requests.send(Event::Revoke(None));
    }

    pub async fn discover(&self, owner: String, target: GitTarget, selection: u64) -> Reply {
        self.request(|ask| Event::Discover {
            selection,
            ask,
            owner,
            key: Uuid::new_v4().to_string(),
            target,
            roots: (self.latest)(),
        })
        .await
    }

    pub async fn inspect(&self, owner: String, key: String) -> Reply {
        self.request(|ask| Event::Inspect {
            ask,
            owner,
            key,
            roots: (self.latest)(),
        })
        .await
    }

    async fn request(&self, event: impl FnOnce(u64) -> Event) -> Reply {
        match self.requests.request(event).await {
            Response::Replied(reply) => reply,
            Response::NotSent | Response::Unanswered => Err(GitFailure::Unavailable),
        }
    }
}

struct Handler {
    latest: Source,
    pending: PendingReplies<u64, Reply>,
    pin: Option<(String, Arc<OnceLock<Checkout>>)>,
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            Effect::Answer(ask, result) => {
                self.pending.complete(ask, result);
            }
            Effect::Release(key) => {
                if self.pin.as_ref().is_some_and(|(active, _)| *active == key) {
                    self.pin = None;
                }
            }
            Effect::Probe { ask, key, open } => {
                if open.is_some() {
                    self.pin = Some((key.clone(), Arc::new(OnceLock::new())));
                }
                let pin = self
                    .pin
                    .as_ref()
                    .filter(|(active, _)| *active == key)
                    .map(|(_, pin)| Arc::downgrade(pin));
                let latest = self.latest.clone();
                events.spawn(async move {
                    let result = supervised(move || {
                        Ok(match pin.and_then(|pin| pin.upgrade()) {
                            Some(pin) => probe(&pin, open),
                            None => Err(GitFailure::Revoked),
                        })
                    })
                    .await
                    .unwrap_or(Err(GitFailure::Unavailable));
                    Some(Event::Observed {
                        ask,
                        key,
                        roots: latest(),
                        result,
                    })
                });
            }
        }
    }
}

fn probe(pin: &OnceLock<Checkout>, open: Option<String>) -> Result<Observed, GitFailure> {
    if let Some(path) = open {
        let checkout = Checkout::open(Path::new(&path)).map_err(|error| match error {
            keepdeck_git::GitError::Spawn(_) | keepdeck_git::GitError::Timeout { .. } => {
                GitFailure::Unavailable
            }
            _ => GitFailure::NotCheckout,
        })?;
        pin.set(checkout).map_err(|_| GitFailure::Changed)?;
    } else {
        pin.get()
            .ok_or(GitFailure::Revoked)?
            .verify()
            .map_err(|_| GitFailure::Changed)?;
    }
    let checkout = pin.get().ok_or(GitFailure::Revoked)?;
    let dir = checkout.selected();
    let branch = repo::current_branch_bytes(dir).map_err(|_| GitFailure::Changed)?;
    let oid = repo::head_commit(dir).map_err(|_| GitFailure::Changed)?;
    if branch != repo::current_branch_bytes(dir).map_err(|_| GitFailure::Changed)? {
        return Err(GitFailure::Changed);
    }
    let head = match (branch.map(|b| b.into_vec().into()), oid) {
        (Some(branch), Some(oid)) => GitHead::Branch { branch, oid },
        (Some(branch), None) => GitHead::Unborn { branch },
        (None, Some(oid)) => GitHead::Detached { oid },
        (None, None) => return Err(GitFailure::Changed),
    };
    checkout.verify().map_err(|_| GitFailure::Changed)?;
    let layout = checkout.layout();
    Ok(Observed {
        at_root: dir == layout.root,
        linked: layout.private != layout.common,
        head,
    })
}
