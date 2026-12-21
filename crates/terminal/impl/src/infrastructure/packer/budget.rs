//! The shared history budget's state: the domain packing machine and the
//! wake registrations addressed by exact sender and work kind.
//!
//! Every event is applied synchronously under one short lock; wake
//! notifications are delivered after it is released. Each notification
//! carries the exact sender and kind; a wake whose target is missing or no
//! longer accepts messages withdraws only that kind's waiting request so a
//! head cannot stay unanswered in the queue while the sender's other waits
//! are untouched.

#[cfg(feature = "bench-window")]
mod meter;
#[cfg(feature = "bench-window")]
pub(crate) use self::meter::Reading;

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
struct WakeSlot(Mutex<Box<dyn Fn(Kind) -> bool + Send>>);

impl WakeSlot {
    fn new(wake: impl Fn(Kind) -> bool + Send + 'static) -> Self {
        let wake: Box<dyn Fn(Kind) -> bool + Send> = Box::new(wake);
        Self(Mutex::new(wake))
    }

    fn wake(&self, kind: Kind) -> bool {
        let slot = lock(&self.0);
        let wake: &(dyn Fn(Kind) -> bool + Send) = &**slot;
        wake(kind)
    }
}

#[derive(Default)]
struct Gate {
    packing: Packing,
    wakes: BTreeMap<Sender, Arc<WakeSlot>>,
    /// Set at shutdown: no new reservation or wake registration is accepted.
    closed: bool,
    /// How long the budget stood each way.
    #[cfg(feature = "bench-window")]
    meter: meter::Meter,
}

#[cfg(feature = "bench-window")]
impl Gate {
    /// An event was applied, with `effects`: the clock is read under the
    /// lock, so the times follow the events' order.
    fn observe(&mut self, effects: &[Effect]) {
        let wakes = effects
            .iter()
            .filter(|effect| matches!(effect, Effect::Wake { .. }))
            .count();
        self.meter
            .observe(std::time::Instant::now(), &self.packing, wakes);
    }
}

/// The budget shared by all packers and feeder senders of one app instance.
#[derive(Default)]
pub(super) struct Budget {
    gate: Mutex<Gate>,
}

impl Budget {
    pub(super) fn register(&self, sender: Sender, wake: impl Fn(Kind) -> bool + Send + 'static) {
        let slot = Arc::new(WakeSlot::new(wake));
        let old = {
            let mut gate = lock(&self.gate);
            if gate.closed {
                return;
            }
            gate.wakes.insert(sender, slot)
        };
        drop(old);
    }

    pub(super) fn unregister(&self, sender: Sender) {
        lock(&self.gate).wakes.remove(&sender);
    }

    /// Reserves `estimate` for `sender` and `kind` if the machine grants it
    /// to that exact request, returning its token.
    pub(super) fn reserve(
        &self,
        sender: Sender,
        kind: Kind,
        estimate: u64,
        priority: Priority,
    ) -> Option<Reservation> {
        let effects = self.apply(Event::Reserve {
            sender,
            kind,
            estimate,
            priority,
        });
        effects.into_iter().find_map(|effect| match effect {
            Effect::Reserved {
                sender: owner,
                kind: granted,
                reservation,
                ..
            } if owner == sender && granted == kind => Some(reservation),
            _ => None,
        })
    }

    pub(super) fn withdraw(&self, sender: Sender, kind: Kind) {
        let _ = self.apply(Event::Withdraw { sender, kind });
    }

    /// Whether the budget still holds a waiting request for this exact
    /// sender and kind.
    pub(super) fn is_waiting(&self, sender: Sender, kind: Kind) -> bool {
        lock(&self.gate).packing.is_waiting_kind(sender, kind)
    }

    pub(super) fn gone(&self, sender: Sender) {
        let (_, wakes) = self.step(Event::Gone { sender }, Some(sender));
        self.deliver(wakes);
    }

    pub(super) fn release(&self, reservation: Reservation) {
        let _ = self.apply(Event::Release { reservation });
    }

    /// Removes every waiting request and its wake registration at shutdown.
    /// Active reservations stay charged until the results that own them are
    /// released; nothing is delivered under the state lock.
    pub(super) fn shutdown(&self) {
        let wakes = {
            let mut gate = lock(&self.gate);
            gate.closed = true;
            let Next { state, .. } = packing::update(&gate.packing, Event::Shutdown);
            if let Some(state) = state {
                gate.packing = state;
            }
            #[cfg(feature = "bench-window")]
            gate.observe(&[]);
            std::mem::take(&mut gate.wakes)
        };
        drop(wakes);
    }

    /// How long the budget stood each way up to now, and since the last
    /// reading: copied under the lock, for the caller to tell out of it.
    #[cfg(feature = "bench-window")]
    pub(super) fn reading(&self) -> Option<meter::Reading> {
        lock(&self.gate).meter.read(std::time::Instant::now())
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
    ) -> (Vec<Effect>, Vec<(Sender, Kind, Option<Arc<WakeSlot>>)>) {
        let mut gate = lock(&self.gate);
        if gate.closed && matches!(event, Event::Reserve { .. }) {
            return (Vec::new(), Vec::new());
        }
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
                Effect::Wake { sender, kind } => {
                    Some((*sender, *kind, gate.wakes.get(sender).cloned()))
                }
                _ => None,
            })
            .collect();
        #[cfg(feature = "bench-window")]
        gate.observe(&effects);
        drop(gate);
        (effects, wakes)
    }

    /// Delivers every wake outside the budget lock. A wake with no target or
    /// whose target refuses the notification withdraws that exact sender and
    /// kind, letting the next waiter proceed without disturbing the sender's
    /// other waiting kinds.
    fn deliver(&self, wakes: Vec<(Sender, Kind, Option<Arc<WakeSlot>>)>) {
        let mut pending: VecDeque<_> = wakes.into();
        while let Some((sender, kind, wake)) = pending.pop_front() {
            let delivered = wake.is_some_and(|wake| wake.wake(kind));
            if !delivered {
                let (_, next) = self.step(Event::Withdraw { sender, kind }, None);
                pending.extend(next);
            }
        }
    }
}
