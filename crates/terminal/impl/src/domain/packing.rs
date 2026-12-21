//! The shared budget and two-class wait for history work across all
//! terminals of one app instance.
//!
//! A reservation holds the worst-case bytes of one job — its input and its
//! result, estimated by VT before the job is taken — from the moment it is
//! granted until the installed or discarded result releases its token. Up to
//! [`MAX_RESERVATIONS`] reservations may be active at once and their
//! estimates may sum to at most [`MAX_RESERVED_BYTES`]. A single job whose
//! estimate is above that sum passes only while the budget is empty; while
//! it is active no other job passes. Every active grant is counted until its
//! one matching release; releasing a token returns exactly the bytes and
//! count of that grant, never a different amount.
//!
//! Waiting requests are kept per exact `(Sender, Kind)`: one terminal
//! opening may wait once for packing and once for reading at the same time.
//! Packing, writing and copying are always background; a read uses the
//! [`Priority`] from `domain::reads`. A copy's reservation is for the part
//! being read, not for the text gathered, which has a limit of its own. Each
//! priority is a FIFO queue, and the selected next request is the front of
//! the visible queue while it has anyone, otherwise the front of the
//! background queue; lower entries in a class never overtake its head, and background never overtakes a waiting visible
//! request. A repeated request of the same kind updates its estimate and
//! priority without adding a duplicate; changing priority moves it to the
//! end of the new class, preserving whether it was already notified.
//!
//! Only one wake notification is outstanding at a time, and a wake reserves
//! nothing. While a notified head has not answered, a newly higher-priority
//! request is queued without another wake for the same free capacity; when
//! the notified request answers, admission rules are applied again to the
//! current queues. A response that is no longer the selected head, or no
//! longer fits, is refused and its notification cleared; the next selected
//! head is then considered once. A release, withdrawal or gone sender
//! recomputes the selection. `Withdraw` removes only the named kind for that
//! sender; `Gone` removes every kind of that exact opening and leaves active
//! reservations until their tokens release.
//!
//! The selected head is admitted directly when its own reserve fits,
//! including a visible read that overtakes waiting background work. A
//! response to a wake is the next `Reserve` or `Withdraw`; a repeated
//! `Reserve` clears the notification first, so a late wake cannot create a
//! second reservation. With only packing requests (all background), this is
//! the same FIFO wait and admission rule as before. The machine is pure and
//! has no ports, channels, threads or timers: it owes no work, and every
//! effect follows from the event that makes it due.

use std::collections::{BTreeMap, VecDeque};

use keepdeck_fsm::{stay, to, Next};
use keepdeck_lifecycle_api::SessionId;

pub use super::reads::Priority;

/// The most active reservations together on one app instance.
pub const MAX_RESERVATIONS: usize = 8;
/// The most estimated bytes active reservations may sum to.
pub const MAX_RESERVED_BYTES: u64 = 16 * 1024 * 1024;

/// One live opening of a terminal that can ask for shared history budget.
/// The pair stays unique among live senders and until late events of an old
/// opening cannot arrive; a reopen uses a new generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sender {
    pub session: SessionId,
    /// Distinguishes one opening of the session from another; a reopen never
    /// uses the earlier opening's generation.
    pub generation: u64,
}

/// The kinds of history work sharing the budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Packing a closed history block; always background.
    Packing,
    /// Reading one history record; takes its priority from reading needs.
    Read,
    /// Writing one prepared history record; always background.
    Write,
    /// Reading one part of a copy's lines; always background.
    Copy,
}

impl Kind {
    /// The effective waiting priority: packing, writing and copying are
    /// always background, a read uses the priority requested from it.
    pub fn priority(self, requested: Priority) -> Priority {
        match self {
            Kind::Packing | Kind::Write | Kind::Copy => Priority::Background,
            Kind::Read => requested,
        }
    }
}

/// One granted reservation's token, unique for the machine's lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reservation(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Wait {
    sender: Sender,
    kind: Kind,
    priority: Priority,
    estimate: u64,
    notified: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Waiting {
    visible: VecDeque<Wait>,
    background: VecDeque<Wait>,
}

impl Waiting {
    fn queue(&self, priority: Priority) -> &VecDeque<Wait> {
        match priority {
            Priority::Background => &self.background,
            Priority::Visible => &self.visible,
        }
    }

    fn queue_mut(&mut self, priority: Priority) -> &mut VecDeque<Wait> {
        match priority {
            Priority::Background => &mut self.background,
            Priority::Visible => &mut self.visible,
        }
    }

    fn is_empty(&self) -> bool {
        self.visible.is_empty() && self.background.is_empty()
    }

    fn locate(&self, sender: Sender, kind: Kind) -> Option<(Priority, usize)> {
        if let Some(index) = self
            .visible
            .iter()
            .position(|wait| wait.sender == sender && wait.kind == kind)
        {
            return Some((Priority::Visible, index));
        }
        self.background
            .iter()
            .position(|wait| wait.sender == sender && wait.kind == kind)
            .map(|index| (Priority::Background, index))
    }

    fn get(&self, sender: Sender, kind: Kind) -> Option<&Wait> {
        let (priority, index) = self.locate(sender, kind)?;
        self.queue(priority).get(index)
    }

    fn get_mut(&mut self, sender: Sender, kind: Kind) -> Option<&mut Wait> {
        let (priority, index) = self.locate(sender, kind)?;
        self.queue_mut(priority).get_mut(index)
    }

    fn remove(&mut self, sender: Sender, kind: Kind) -> Option<Wait> {
        let (priority, index) = self.locate(sender, kind)?;
        self.queue_mut(priority).remove(index)
    }

    fn remove_sender(&mut self, sender: Sender) {
        self.visible.retain(|wait| wait.sender != sender);
        self.background.retain(|wait| wait.sender != sender);
    }

    fn push(&mut self, wait: Wait) {
        self.queue_mut(wait.priority).push_back(wait);
    }

    /// The one selected next request: visible ahead of background, FIFO
    /// within either class.
    fn front(&self) -> Option<&Wait> {
        self.visible.front().or_else(|| self.background.front())
    }

    fn any_notified(&self) -> bool {
        self.visible
            .iter()
            .chain(self.background.iter())
            .any(|wait| wait.notified)
    }
}

/// The slots and the bytes taken: by the active reservations, or by them and
/// requests counted in as if they were granted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Load {
    slots: usize,
    bytes: u64,
}

impl Load {
    /// The one check of room: the load with `estimate` bytes more in a slot
    /// of their own, or `None` when they do not fit. An empty budget takes a
    /// job of any size; beside another, a slot must be free and the sum
    /// within [`MAX_RESERVED_BYTES`], so nothing passes beside a job above it.
    fn with(self, estimate: u64) -> Option<Load> {
        let bytes = self.bytes.checked_add(estimate)?;
        let fits = self.slots == 0
            || (self.slots < MAX_RESERVATIONS && bytes <= MAX_RESERVED_BYTES);
        fits.then_some(Load {
            slots: self.slots + 1,
            bytes,
        })
    }
}

/// One app instance's active reservations and waiting senders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packing {
    /// Each active reservation's token and exact estimated bytes.
    active: BTreeMap<Reservation, u64>,
    /// The sum of `active`'s bytes, there to check against the limit without
    /// adding them anew.
    used: u64,
    /// The next token number; `None` once the u64 space is spent.
    next: Option<u64>,
    /// Waiting requests by priority, FIFO within each class.
    waiting: Waiting,
}

impl Default for Packing {
    fn default() -> Self {
        Self {
            active: BTreeMap::new(),
            used: 0,
            next: Some(0),
            waiting: Waiting::default(),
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

    /// Whether `sender` has a waiting request of any kind.
    pub fn is_waiting(&self, sender: Sender) -> bool {
        [Kind::Packing, Kind::Read, Kind::Write, Kind::Copy]
            .into_iter()
            .any(|kind| self.is_waiting_kind(sender, kind))
    }

    /// Whether `sender` has a waiting request of `kind`.
    pub fn is_waiting_kind(&self, sender: Sender, kind: Kind) -> bool {
        self.waiting.locate(sender, kind).is_some()
    }

    /// What the active reservations take.
    fn load(&self) -> Load {
        Load {
            slots: self.active.len(),
            bytes: self.used,
        }
    }

    /// Whether `estimate` bytes may be granted now: there is a token to
    /// issue, and room for them.
    fn fits(&self, estimate: u64) -> bool {
        self.next.is_some() && self.load().with(estimate).is_some()
    }

    /// Grants `estimate` bytes to `sender` for `kind`, returning its token
    /// effect, or `None` when no token can be issued or the sum would
    /// overflow.
    fn issue(&mut self, sender: Sender, kind: Kind, estimate: u64) -> Option<Effect> {
        let reservation = Reservation(self.next?);
        let next = reservation.0.checked_add(1);
        let used = self.used.checked_add(estimate)?;
        self.active.insert(reservation, estimate);
        self.used = used;
        self.next = next;
        Some(Effect::Reserved {
            sender,
            kind,
            reservation,
            bytes: estimate,
        })
    }
}

/// What holds the head of the queue back, told to a bench alone.
#[cfg(feature = "bench-window")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// No request waits.
    Nobody,
    /// Every slot is taken.
    Slots,
    /// A slot is free, but the head's job or the one active is above
    /// [`MAX_RESERVED_BYTES`], and passes only alone.
    Large,
    /// A slot is free, but the head's bytes do not fit beside those reserved.
    Bytes,
    /// The head fits, and the one wake is out, not answered yet. `next`: the
    /// request after the head would fit too, once the head has its place. At
    /// least that one is held back by the answer alone; those behind it are
    /// not looked at.
    Woken { next: bool },
}

#[cfg(feature = "bench-window")]
impl Packing {
    /// How the budget stands after an event, by the admission rule as it is;
    /// no queue is walked.
    pub(crate) fn standing(&self) -> Standing {
        let Waiting {
            visible,
            background,
        } = &self.waiting;
        let Some(head) = self.waiting.front() else {
            return Standing::Nobody;
        };
        if self.fits(head.estimate) {
            // Only the front of a class is ever woken, and it stays there
            // until it answers.
            debug_assert!(
                [visible.front(), background.front()]
                    .into_iter()
                    .flatten()
                    .any(|wait| wait.notified),
                "a head that fits is woken, or waits for the answer to a wake"
            );
            let next = if visible.is_empty() {
                background.get(1)
            } else {
                visible.get(1).or_else(|| background.front())
            };
            let next = self
                .load()
                .with(head.estimate)
                .zip(next)
                .is_some_and(|(load, next)| load.with(next.estimate).is_some());
            return Standing::Woken { next };
        }
        if self.active.len() >= MAX_RESERVATIONS {
            Standing::Slots
        } else if head.estimate > MAX_RESERVED_BYTES || self.used > MAX_RESERVED_BYTES {
            Standing::Large
        } else {
            Standing::Bytes
        }
    }
}

/// What reaches the shared history budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// `sender` offers one request of `kind` with `estimate` bytes and a
    /// requested priority (only a read's is heeded). A repeated
    /// request of the same `(sender, kind)` updates estimate and priority
    /// without adding a second wait.
    Reserve {
        sender: Sender,
        kind: Kind,
        estimate: u64,
        priority: Priority,
    },
    /// The result of the grant identified by `reservation` was installed or
    /// discarded: return exactly that grant's cost. Unknown or repeated
    /// releases change nothing.
    Release { reservation: Reservation },
    /// `sender` no longer offers its waiting request of `kind`; only that
    /// kind is removed and the selection is recomputed. Active reservations
    /// are untouched.
    Withdraw { sender: Sender, kind: Kind },
    /// `sender` is gone (its terminal closed); every waiting kind of this
    /// exact opening leaves and the selection is recomputed. Active
    /// reservations stay until released by their tokens. No later `Reserve`
    /// or `Withdraw` of this opening follows.
    Gone { sender: Sender },
    /// Shutdown: every waiting request leaves, while active reservations stay
    /// charged until their own tokens release. No later waiting request can
    /// arrive after this.
    Shutdown,
}

/// What the shared history budget asks of the outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// The sender now holds a reservation for `bytes` of `kind`; release
    /// `reservation` once the result is installed or discarded.
    Reserved {
        sender: Sender,
        kind: Kind,
        reservation: Reservation,
        bytes: u64,
    },
    /// A new waiting request of `kind` exists; no budget was reserved for
    /// it. A repeated request of the same kind does not repeat this effect.
    Waiting { sender: Sender, kind: Kind },
    /// The selected waiting request of `kind` fits now and should retry its
    /// reservation. Wake reserves nothing.
    Wake { sender: Sender, kind: Kind },
}

/// What `event` does to the shared budget and the effects it causes.
pub fn update(state: &Packing, event: Event) -> Next<Packing, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    match event {
        Event::Reserve {
            sender,
            kind,
            estimate,
            priority,
        } => reserve(&mut next, sender, kind, estimate, priority, &mut effects),
        Event::Release { reservation } => release(&mut next, reservation),
        Event::Withdraw { sender, kind } => {
            let _ = next.waiting.remove(sender, kind);
        }
        Event::Gone { sender } => next.waiting.remove_sender(sender),
        Event::Shutdown => next.waiting = Waiting::default(),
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

fn reserve(
    state: &mut Packing,
    sender: Sender,
    kind: Kind,
    estimate: u64,
    requested: Priority,
    effects: &mut Vec<Effect>,
) {
    let priority = kind.priority(requested);
    let existing = state.waiting.locate(sender, kind).is_some();
    if let Some((old_priority, _)) = state.waiting.locate(sender, kind) {
        if old_priority == priority {
            if let Some(wait) = state.waiting.get_mut(sender, kind) {
                wait.estimate = estimate;
            }
        } else {
            let mut wait = state
                .waiting
                .remove(sender, kind)
                .expect("a located waiting request is present");
            wait.priority = priority;
            wait.estimate = estimate;
            state.waiting.push(wait);
        }
    } else {
        state.waiting.push(Wait {
            sender,
            kind,
            priority,
            estimate,
            notified: false,
        });
    }
    let selected = state
        .waiting
        .front()
        .is_some_and(|wait| wait.sender == sender && wait.kind == kind);
    if selected && state.fits(estimate) {
        if let Some(effect) = state.issue(sender, kind, estimate) {
            let _ = state.waiting.remove(sender, kind);
            effects.push(effect);
            return;
        }
    }
    if let Some(wait) = state.waiting.get_mut(sender, kind) {
        wait.notified = false;
    }
    if !existing {
        effects.push(Effect::Waiting { sender, kind });
    }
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

/// Wakes the selected head once when it fits and nothing is notified yet;
/// notification reserves nothing. With visible pending, background does not
/// overtake it; within a class the front is never bypassed.
fn settle(state: &mut Packing, effects: &mut Vec<Effect>) {
    if state.waiting.any_notified() {
        return;
    }
    let Some(head) = state.waiting.front() else {
        return;
    };
    let (sender, kind, estimate) = (head.sender, head.kind, head.estimate);
    if !state.fits(estimate) {
        return;
    }
    if let Some(head) = state.waiting.get_mut(sender, kind) {
        head.notified = true;
    }
    effects.push(Effect::Wake { sender, kind });
}

#[cfg(test)]
mod tests;
