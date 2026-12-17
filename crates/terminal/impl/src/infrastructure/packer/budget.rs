//! The shared history budget's state: the domain packing machine and the
//! wake registrations addressed by exact sender pair.
//!
//! Every event is applied synchronously under one short lock; wake
//! notifications are delivered after it is released. A wake whose target is
//! missing or no longer accepts messages withdraws that sender's waiting
//! request so a head cannot stay unanswered in the queue. This existing
//! Packer path currently maps only `Kind::Packing` requests and wakes; read
//! callers map their kind and priority here in a later step.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use keepdeck_fsm::Next;

use crate::domain::packing::{
    self, Effect, Event, Kind, Packing, Priority, Reservation, Sender,
};
use crate::infrastructure::render_loop::lock;

/// The registered target for one live sender. Kept behind its own lock so a
/// wake callback need only be `Send`, not `Sync`, and is invoked with the
/// budget lock released.
struct WakeSlot(Mutex<Box<dyn Fn() -> bool + Send>>);

impl WakeSlot {
    fn new(wake: impl Fn() -> bool + Send + 'static) -> Self {
        let wake: Box<dyn Fn() -> bool + Send> = Box::new(wake);
        Self(Mutex::new(wake))
    }

    fn wake(&self) -> bool {
        let slot = lock(&self.0);
        let wake: &(dyn Fn() -> bool + Send) = &**slot;
        wake()
    }
}

#[derive(Default)]
struct Gate {
    packing: Packing,
    wakes: BTreeMap<Sender, Arc<WakeSlot>>,
}

/// The budget shared by all packers and feeder senders of one app instance.
#[derive(Default)]
pub(super) struct Budget {
    gate: Mutex<Gate>,
}

impl Budget {
    pub(super) fn register(&self, sender: Sender, wake: impl Fn() -> bool + Send + 'static) {
        lock(&self.gate)
            .wakes
            .insert(sender, Arc::new(WakeSlot::new(wake)));
    }

    pub(super) fn unregister(&self, sender: Sender) {
        lock(&self.gate).wakes.remove(&sender);
    }

    /// Reserves `estimate` for `sender` if the machine grants it to that
    /// exact sender, returning its token.
    pub(super) fn reserve(&self, sender: Sender, estimate: u64) -> Option<Reservation> {
        let effects = self.apply(Event::Reserve {
            sender,
            kind: Kind::Packing,
            estimate,
            priority: Priority::Background,
        });
        effects.into_iter().find_map(|effect| match effect {
            Effect::Reserved {
                sender: owner,
                kind: Kind::Packing,
                reservation,
                ..
            } if owner == sender => Some(reservation),
            _ => None,
        })
    }

    pub(super) fn withdraw(&self, sender: Sender) {
        let _ = self.apply(Event::Withdraw {
            sender,
            kind: Kind::Packing,
        });
    }

    pub(super) fn gone(&self, sender: Sender) {
        let (_, wakes) = self.step(Event::Gone { sender }, Some(sender));
        self.deliver(wakes);
    }

    pub(super) fn release(&self, reservation: Reservation) {
        let _ = self.apply(Event::Release { reservation });
    }

    fn apply(&self, event: Event) -> Vec<Effect> {
        let (effects, wakes) = self.step(event, None);
        self.deliver(wakes);
        effects
    }

    fn step(
        &self,
        event: Event,
        unregister: Option<Sender>,
    ) -> (Vec<Effect>, Vec<(Sender, Option<Arc<WakeSlot>>)>) {
        let mut gate = lock(&self.gate);
        let Next { state, effects } = packing::update(&gate.packing, event);
        if let Some(state) = state {
            gate.packing = state;
        }
        if let Some(sender) = unregister {
            gate.wakes.remove(&sender);
        }
        let wakes = effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Wake {
                    sender,
                    kind: Kind::Packing,
                } => Some((*sender, gate.wakes.get(sender).cloned())),
                _ => None,
            })
            .collect();
        drop(gate);
        (effects, wakes)
    }

    /// Delivers every wake outside the budget lock. A wake with no target or
    /// whose target refuses the notification withdraws that sender, letting
    /// the next waiter proceed instead of leaving an unanswered head.
    fn deliver(&self, wakes: Vec<(Sender, Option<Arc<WakeSlot>>)>) {
        let mut pending: VecDeque<_> = wakes.into();
        while let Some((sender, wake)) = pending.pop_front() {
            let delivered = wake.is_some_and(|wake| wake.wake());
            if !delivered {
                let (_, next) = self.step(
                    Event::Withdraw {
                        sender,
                        kind: Kind::Packing,
                    },
                    None,
                );
                pending.extend(next);
            }
        }
    }
}
