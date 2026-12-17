//! The budget and FIFO wait for history packing across all terminals of one
//! app instance.
//!
//! A reservation holds the worst-case bytes of one packing job — its input
//! and its packed result, estimated by VT before the job is taken — from the
//! moment it is granted until the installed or discarded result releases its
//! token. Up to [`MAX_RESERVATIONS`] reservations may be active at once and
//! their estimates may sum to at most [`MAX_RESERVED_BYTES`]. A single job
//! whose estimate is above that sum passes only while the budget is empty;
//! while it is active no other job passes. Every active grant is counted
//! until its one matching release; releasing a token returns exactly the
//! bytes and count of that grant, never a different amount.
//!
//! A sender that cannot pass keeps one waiting request per opening of a
//! terminal. A sender is its session and that opening's generation, so a
//! reopened terminal is a different sender: a waiting request, withdrawal,
//! wake or gone event of one opening never matches another's. Senders wait
//! in FIFO order: only the head may be woken, and new requests — however
//! small — join the tail while anyone waits instead of passing a waiting
//! large job. Waiting requests reserve no bytes and do not count against the
//! active budget; a wake only asks the head to retry with the real estimate
//! of the candidate VT offers now. If the candidate disappeared, the sender withdraws and the
//! next head may be woken. A release frees budget; a withdrawal or gone
//! sender frees its waiting place — either may wake the new head when the
//! budget fits that head's estimate. A head is woken once per eligibility;
//! further releases while it is already notified do not wake it again.
//! Repeated refusals keep the one waiting request and never enqueue another.
//!
//! The machine is pure and has no ports, channels, threads or timers: it
//! owes no work, and every effect follows from the event that makes it due.

use std::collections::{BTreeMap, VecDeque};

use keepdeck_fsm::{stay, to, Next};
use keepdeck_lifecycle_api::SessionId;

/// The most packing reservations active together on one app instance.
pub const MAX_RESERVATIONS: usize = 8;
/// The most estimated bytes active packing reservations may sum to.
pub const MAX_RESERVED_BYTES: u64 = 16 * 1024 * 1024;

/// One live opening of a terminal that can ask for packing budget. The pair
/// stays unique among live senders and until late events of an old opening
/// cannot arrive; a reopen uses a new generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sender {
    pub session: SessionId,
    /// Distinguishes one opening of the session from another; a reopen never
    /// uses the earlier opening's generation.
    pub generation: u64,
}

/// One granted reservation's token, unique for the machine's lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reservation(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Wait {
    sender: Sender,
    estimate: u64,
    notified: bool,
}

/// One app instance's active packing reservations and waiting senders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packing {
    /// Each active reservation's token and exact estimated bytes.
    active: BTreeMap<Reservation, u64>,
    /// The sum of `active`'s bytes, there to check against the limit without
    /// adding them anew.
    used: u64,
    /// The next token number; `None` once the u64 space is spent.
    next: Option<u64>,
    /// Waiting senders in FIFO order, each sender at most once.
    waiting: VecDeque<Wait>,
}

impl Default for Packing {
    fn default() -> Self {
        Self {
            active: BTreeMap::new(),
            used: 0,
            next: Some(0),
            waiting: VecDeque::new(),
        }
    }
}

impl Packing {
    /// A budget with no active reservation and no waiting sender.
    pub fn new() -> Self {
        Self::default()
    }

    /// The bytes currently held by active reservations.
    pub fn used_bytes(&self) -> u64 {
        self.used
    }

    /// How many reservations are active now.
    pub fn reserved_count(&self) -> usize {
        self.active.len()
    }

    /// Whether `sender` has a waiting request.
    pub fn is_waiting(&self, sender: Sender) -> bool {
        self.waiting.iter().any(|wait| wait.sender == sender)
    }

    /// Whether `estimate` bytes may be granted now, including the lone large
    /// job rule. Every sum is checked.
    fn fits(&self, estimate: u64) -> bool {
        if self.next.is_none() {
            return false;
        }
        if self.active.is_empty() {
            return true;
        }
        estimate <= MAX_RESERVED_BYTES
            && self.active.len() < MAX_RESERVATIONS
            && self
                .used
                .checked_add(estimate)
                .is_some_and(|total| total <= MAX_RESERVED_BYTES)
    }

    /// Grants `estimate` bytes to `sender`, returning its token effect, or
    /// `None` when no token can be issued or the sum would overflow.
    fn issue(&mut self, sender: Sender, estimate: u64) -> Option<Effect> {
        let reservation = Reservation(self.next?);
        let next = reservation.0.checked_add(1);
        let used = self.used.checked_add(estimate)?;
        self.active.insert(reservation, estimate);
        self.used = used;
        self.next = next;
        Some(Effect::Reserved {
            sender,
            reservation,
            bytes: estimate,
        })
    }
}

/// What reaches the packing budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// `sender` offers one VT packing candidate whose exact reservation
    /// estimate is `estimate` bytes. If it is already waiting this replaces
    /// that waiting request's estimate without changing its queue place.
    Reserve { sender: Sender, estimate: u64 },
    /// The result of the grant identified by `reservation` was installed or
    /// discarded: return exactly that grant's cost. Unknown or repeated
    /// releases change nothing.
    Release { reservation: Reservation },
    /// `sender` no longer offers its waiting candidate (it disappeared or
    /// the sender changed its mind); its waiting request leaves and the next
    /// head may be woken. Active reservations are untouched.
    Withdraw { sender: Sender },
    /// `sender` is gone (its terminal closed); its waiting request leaves and
    /// the next head may be woken. Active reservations stay until released by
    /// their tokens. No later `Reserve` or `Withdraw` of this opening follows.
    Gone { sender: Sender },
}

/// What the packing budget asks of the outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// The sender now holds a reservation for `bytes`; release
    /// `reservation` once the result is installed or discarded.
    Reserved {
        sender: Sender,
        reservation: Reservation,
        bytes: u64,
    },
    /// The sender has one waiting request; no budget was reserved for it.
    Waiting { sender: Sender },
    /// The sender is the head of the wait queue and its recorded estimate
    /// fits now: retry with the real estimate of the candidate VT offers.
    Wake { sender: Sender },
}

/// What `event` does to the packing budget and the effects it causes.
pub fn update(state: &Packing, event: Event) -> Next<Packing, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    match event {
        Event::Reserve { sender, estimate } => {
            reserve(&mut next, sender, estimate, &mut effects);
        }
        Event::Release { reservation } => release(&mut next, reservation),
        Event::Withdraw { sender } | Event::Gone { sender } => leave(&mut next, sender),
    }
    settle(&mut next, &mut effects);
    let mut done: Next<Packing, Effect> = if next == *state {
        stay()
    } else {
        to(next)
    };
    for effect in effects {
        done = done.run(effect);
    }
    done
}

fn reserve(state: &mut Packing, sender: Sender, estimate: u64, effects: &mut Vec<Effect>) {
    if let Some(at) = state
        .waiting
        .iter()
        .position(|wait| wait.sender == sender)
    {
        state.waiting[at].estimate = estimate;
        if at == 0 {
            if state.fits(estimate) {
                if let Some(effect) = state.issue(sender, estimate) {
                    state.waiting.pop_front();
                    effects.push(effect);
                } else {
                    state.waiting[0].notified = false;
                }
            } else {
                state.waiting[0].notified = false;
            }
        }
        return;
    }
    if state.waiting.is_empty() && state.fits(estimate) {
        if let Some(effect) = state.issue(sender, estimate) {
            effects.push(effect);
            return;
        }
    }
    state.waiting.push_back(Wait {
        sender,
        estimate,
        notified: false,
    });
    effects.push(Effect::Waiting { sender });
}

fn release(state: &mut Packing, reservation: Reservation) {
    let Some(bytes) = state.active.remove(&reservation) else {
        return;
    };
    state.used = state
        .used
        .checked_sub(bytes)
        .expect("a held reservation's bytes are part of the used sum");
}

fn leave(state: &mut Packing, sender: Sender) {
    state.waiting.retain(|wait| wait.sender != sender);
}

/// Wakes the waiting head once when its recorded estimate fits, marking it
/// notified so later releases do not wake it again. Lower senders never
/// overtake a waiting head.
fn settle(state: &mut Packing, effects: &mut Vec<Effect>) {
    let Some(head) = state.waiting.front() else {
        return;
    };
    let (sender, estimate, notified) = (head.sender, head.estimate, head.notified);
    if notified || !state.fits(estimate) {
        return;
    }
    if let Some(head) = state.waiting.front_mut() {
        head.notified = true;
        effects.push(Effect::Wake { sender });
    }
}
