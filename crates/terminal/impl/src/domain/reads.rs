//! One terminal's coalesced read needs and its single issued read attempt.
//!
//! Each consumer `Source` has one current `Need`, identified by its request
//! id. A replacement with the same request id updates that need in place;
//! a new request id replaces it and starts a new wait. Cancellation removes
//! only the matching current request. Needs are grouped by the full
//! [`Reserve`] (session, generation and id): a group needs a full read when
//! any member does, because a full read covers geometry; its priority is
//! the highest member priority (visible before background), and among
//! equal groups the oldest waiting need goes first. Cancelling one source
//! leaves the other sources' needs untouched.
//!
//! A read ahead ([`Source::Ahead`]) and one of a search's count
//! ([`Source::Count`]) give way to everything else, and neither to the
//! other: they go as they came. A group only such needs ask for comes after
//! all the others, whatever their priority, and an attempt only they cover
//! is cancelled while it is still queued, once another source needs what it
//! does not bring: they go on waiting for a later attempt. A record both
//! kinds ask for is read once, in the other source's turn.
//!
//! Selection ([`Reads::choice`]) is pure and revisable: while the caller
//! waits for admission outside this machine, changing needs are simply
//! reflected in the next choice; no issuance loop runs. [`Event::Issue`] is
//! sent only when admission is available; it mints the exact attempt id,
//! stores that one issued attempt and emits [`Effect::Enqueue`]. Until it is
//! started, a new covered need joins it, raising its priority emits an
//! addressed [`Effect::Promote`], and losing every covered need emits an
//! addressed [`Effect::Cancel`] while keeping the attempt charged until a
//! matching finish. A started attempt is never restarted or promoted; a
//! need arriving after its consumers left joins the still-running attempt
//! without a second read, while a new need arriving while a queued cancel
//! is pending waits for the next attempt (unless the queue reports that
//! attempt started first, in which case the need joins it).
//!
//! A geometry attempt does not cover a full need: that need waits for the
//! geometry attempt to finish and is then issued as a separate full attempt.
//! A cancelled attempt remains the one issued attempt until its matching
//! finish (loaded, failed or cancelled); a late finish or start of another
//! attempt id changes nothing. A failed finished attempt reports each
//! attached current need once and removes it, without an automatic retry,
//! leaving the next waiting needs for a new admission. A temporary obstacle
//! emits `Release`, clearing that exact issued attempt while keeping every
//! current need waiting and emitting neither success nor failure. The state keeps only
//! metadata — ids, full [`Reserve`]s, kinds, priorities, wait order and
//! attempt phase — never bodies, results or queued work. Matching a result
//! to the VT read job that produced it remains the VT owner's
//! responsibility; this machine only matches its own attempt id.

use std::collections::BTreeMap;

use keepdeck_fsm::{stay, to, Next};

pub use keepdeck_vt::Reserve;

use super::jumps::PassId;
use super::layout::ViewId;

/// A consumer of read data within one terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// The terminal's history window.
    Window,
    /// The frame being prepared for this view.
    Frame(ViewId),
    /// The pass that counts the exact height for a thumb's jump: its own
    /// source, as its view may have a frame prepared meanwhile. Its needs are
    /// of [`Priority::Background`], never ahead of a frame's.
    Jump(PassId),
    /// The reading of the text under this view's pointer, one at a time: what
    /// a press asked for, [`Priority::Visible`], or else the link there,
    /// [`Priority::Background`].
    Text(ViewId),
    /// The record this view comes to next if it scrolls on, which nothing
    /// shown waits for: [`Priority::Background`], and after every awaited
    /// source's.
    Ahead(ViewId),
    /// The record this view's search comes to as it counts the history:
    /// [`Priority::Background`], and after every awaited source's too.
    Count(ViewId),
    /// The record a page of this view's search waits for, one at a time:
    /// [`Priority::Visible`] when the person waits for the hit it brings,
    /// else [`Priority::Background`].
    Page(ViewId),
}

impl Source {
    /// Whether what is shown, or the person, waits for its read.
    fn awaited(self) -> bool {
        !matches!(self, Source::Ahead(_) | Source::Count(_))
    }
}

/// One source's current request identity. A newer request replaces an older
/// one; a cancellation naming another request id changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(pub u64);

/// The exact identity of one issued read attempt, minted by [`Reads`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttemptId(pub u64);

/// How much a need asks from one record: geometry alone or the full body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadKind {
    /// Only the record's geometry is needed.
    Geometry,
    /// The full body (and therefore its geometry) is needed.
    Full,
}

impl ReadKind {
    /// Whether a read of this kind satisfies a need of `need`.
    pub fn covers(self, need: ReadKind) -> bool {
        match self {
            ReadKind::Full => true,
            ReadKind::Geometry => need == ReadKind::Geometry,
        }
    }
}

/// How urgent a read need is. Visible is greater than Background.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// Background work, such as search beyond the visible area.
    Background,
    /// Work for the visible area.
    Visible,
}

/// A source's current need, as published by [`Reads`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Need {
    pub source: Source,
    pub request: RequestId,
    pub reserve: Reserve,
    pub kind: ReadKind,
    pub priority: Priority,
}

/// The coalesced read selected from current waiting needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub reserve: Reserve,
    pub kind: ReadKind,
    pub priority: Priority,
}

/// The one issued read attempt, as published by [`Reads`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: AttemptId,
    pub reserve: Reserve,
    pub kind: ReadKind,
    /// The highest priority emitted for this attempt while it was waiting.
    pub priority: Priority,
    /// The queue/VT started this attempt; it is not promoted or restarted.
    pub started: bool,
    /// A queued attempt whose covered needs all left has had its cancel sent
    /// and waits for its matching finish before another attempt is issued.
    pub cancel_requested: bool,
}

impl Attempt {
    /// Whether this attempt's read can satisfy a need for `reserve` of
    /// `kind`.
    pub fn covers(&self, reserve: Reserve, kind: ReadKind) -> bool {
        self.reserve == reserve && self.kind.covers(kind)
    }
}

/// What reaches the read-needs machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// `source`'s current need for its given request identity. A new
    /// request id replaces an older need from that source; the same id
    /// updates it in place and keeps its waiting position.
    Need {
        source: Source,
        request: RequestId,
        reserve: Reserve,
        kind: ReadKind,
        priority: Priority,
    },
    /// `source` no longer needs the request named by `request`. A stale
    /// request id does not remove a newer need.
    Cancel { source: Source, request: RequestId },
    /// Admission is available: issue the current best choice as the one
    /// attempt (does nothing while an attempt is already issued).
    Issue,
    /// The queue started the issued attempt with this exact identity.
    Started { attempt: AttemptId },
    /// The attempt with this exact identity ended. Only a matching issued
    /// attempt changes state; a late result of an older attempt is ignored.
    Finished { attempt: AttemptId, outcome: Outcome },
    /// `reserve` cannot be read, as found before an attempt was issued. Every
    /// current waiting need for that reserve fails once without waiting or
    /// retrying, emitting `Failed` for each.
    Unavailable { reserve: Reserve },
    /// `reserve` left the history before an attempt was issued: the same,
    /// emitting `Dropped` for each.
    Vanished { reserve: Reserve },
    /// The attempt stopped on a temporary obstacle and is released back to
    /// waiting: the issued attempt is cleared only when its id matches, all
    /// current needs stay as they are, and no Loaded/Failed is emitted.
    Release { attempt: AttemptId },
}

/// How the issued attempt ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The read loaded successfully; covered needs are fulfilled.
    Loaded,
    /// Reading failed (I/O or verification); attached consumers are told
    /// once and their failed needs are dropped.
    Failed,
    /// The attempt ended without data, though no reading failed: it was
    /// cancelled, its answer came for a record no longer held, or the session
    /// closed. Attached consumers, if any, are told once and queued cancellation frees the slot without notifying needs
    /// that arrived after cancellation was requested.
    Cancelled,
}

/// What the read-needs machine asks the outside to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Hand this exact attempt to the read queue/admission path.
    Enqueue {
        attempt: AttemptId,
        reserve: Reserve,
        kind: ReadKind,
        priority: Priority,
    },
    /// Raise the still-waiting queued job with this exact attempt id.
    Promote { attempt: AttemptId, priority: Priority },
    /// Cancel the still-waiting queued job with this exact attempt id.
    Cancel { attempt: AttemptId },
    /// Tell the consumer that this exact current request loaded successfully
    /// once.
    Loaded { source: Source, request: RequestId },
    /// Tell the consumer that this exact current request failed once.
    Failed { source: Source, request: RequestId },
    /// Tell the consumer once that this exact current request brings
    /// nothing, though no reading failed.
    Dropped { source: Source, request: RequestId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StoredNeed {
    source: Source,
    request: RequestId,
    reserve: Reserve,
    kind: ReadKind,
    priority: Priority,
    order: u64,
}

impl StoredNeed {
    fn need(self) -> Need {
        Need {
            source: self.source,
            request: self.request,
            reserve: self.reserve,
            kind: self.kind,
            priority: self.priority,
        }
    }

    fn key(self) -> (u64, u64, u64) {
        (self.reserve.session, self.reserve.generation, self.reserve.id)
    }

    fn turn(self) -> Turn {
        Turn {
            ahead: !self.source.awaited(),
            order: self.order,
        }
    }
}

/// When a need came, the awaited ones before those nothing shown waits for.
/// A group's is its first need's: one of those lends it no earlier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Turn {
    ahead: bool,
    order: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Group {
    reserve: Reserve,
    kind: ReadKind,
    priority: Priority,
    turn: Turn,
}

/// One terminal's read needs and its at most one issued attempt.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Reads {
    /// One current need per source; no request history is kept.
    needs: BTreeMap<Source, StoredNeed>,
    next_order: u64,
    next_attempt: u64,
    attempt: Option<Attempt>,
}

impl Reads {
    /// A machine with no needs and no issued attempt.
    pub fn new() -> Self {
        Self::default()
    }

    /// The next waiting group, if any, that a new issue would select.
    /// Needs already covered by the issued attempt are not waiting; this is
    /// pure and can be called as often as needed while admission is pending.
    pub fn choice(&self) -> Option<Choice> {
        let mut groups: BTreeMap<(u64, u64, u64), Group> = BTreeMap::new();
        for need in self.needs.values() {
            if self.attached(need) {
                continue;
            }
            let group = groups.entry(need.key()).or_insert(Group {
                reserve: need.reserve,
                kind: need.kind,
                priority: need.priority,
                turn: need.turn(),
            });
            if need.kind == ReadKind::Full {
                group.kind = ReadKind::Full;
            }
            if need.priority > group.priority {
                group.priority = need.priority;
            }
            group.turn = group.turn.min(need.turn());
        }
        groups
            .into_values()
            .min_by(|a, b| {
                a.turn
                    .ahead
                    .cmp(&b.turn.ahead)
                    .then(b.priority.cmp(&a.priority))
                    .then(a.turn.order.cmp(&b.turn.order))
                    .then_with(|| key(a.reserve).cmp(&key(b.reserve)))
            })
            .map(|group| Choice {
                reserve: group.reserve,
                kind: group.kind,
                priority: group.priority,
            })
    }

    /// The one issued attempt, if any.
    pub fn attempt(&self) -> Option<Attempt> {
        self.attempt
    }

    /// `source`'s current need.
    pub fn need(&self, source: Source) -> Option<Need> {
        self.needs.get(&source).copied().map(StoredNeed::need)
    }

    /// All current needs, in source order.
    pub fn needs(&self) -> impl Iterator<Item = Need> + '_ {
        self.needs.values().copied().map(StoredNeed::need)
    }

    fn fresh_order(&mut self) -> u64 {
        let order = self.next_order;
        self.next_order = self.next_order.saturating_add(1);
        order
    }

    /// Whether `need` belongs to the currently issued attempt: covered by
    /// its record and kind, not a queued attempt whose cancel is pending,
    /// and always when the attempt has started.
    fn attached(&self, need: &StoredNeed) -> bool {
        let Some(attempt) = self.attempt else {
            return false;
        };
        if !attempt.covers(need.reserve, need.kind) {
            return false;
        }
        attempt.started || !attempt.cancel_requested
    }

    fn set_need(
        &mut self,
        source: Source,
        request: RequestId,
        reserve: Reserve,
        kind: ReadKind,
        priority: Priority,
        effects: &mut Vec<Effect>,
    ) {
        let old = self.needs.get(&source).copied();
        let order = match old {
            Some(old) if old.request == request => old.order,
            _ => self.fresh_order(),
        };
        let need = StoredNeed {
            source,
            request,
            reserve,
            kind,
            priority,
            order,
        };
        self.needs.insert(source, need);
        if let Some(attempt) = self.attempt {
            if !attempt.started
                && !attempt.cancel_requested
                && attempt.covers(need.reserve, need.kind)
                && need.priority > attempt.priority
            {
                if let Some(active) = &mut self.attempt {
                    active.priority = need.priority;
                }
                effects.push(Effect::Promote {
                    attempt: attempt.id,
                    priority: need.priority,
                });
            }
        }
        self.settle(effects);
    }

    fn cancel(&mut self, source: Source, request: RequestId, effects: &mut Vec<Effect>) {
        let matches = self
            .needs
            .get(&source)
            .is_some_and(|need| need.request == request);
        if !matches {
            return;
        }
        self.needs.remove(&source);
        self.settle(effects);
    }

    fn issue(&mut self, effects: &mut Vec<Effect>) {
        if self.attempt.is_some() {
            return;
        }
        let Some(choice) = self.choice() else {
            return;
        };
        let Some(next) = self.next_attempt.checked_add(1) else {
            return;
        };
        let id = AttemptId(self.next_attempt);
        self.next_attempt = next;
        self.attempt = Some(Attempt {
            id,
            reserve: choice.reserve,
            kind: choice.kind,
            priority: choice.priority,
            started: false,
            cancel_requested: false,
        });
        effects.push(Effect::Enqueue {
            attempt: id,
            reserve: choice.reserve,
            kind: choice.kind,
            priority: choice.priority,
        });
    }

    fn started(&mut self, id: AttemptId) {
        if let Some(attempt) = &mut self.attempt {
            if attempt.id == id {
                attempt.started = true;
                attempt.cancel_requested = false;
            }
        }
    }

    fn finished(&mut self, id: AttemptId, outcome: Outcome, effects: &mut Vec<Effect>) {
        let Some(attempt) = self.attempt else {
            return;
        };
        if attempt.id != id {
            return;
        }
        let affected: Vec<(Source, RequestId)> = self
            .needs
            .values()
            .filter(|need| self.attached(*need))
            .map(|need| (need.source, need.request))
            .collect();
        for (source, request) in affected {
            self.needs.remove(&source);
            match outcome {
                Outcome::Loaded => effects.push(Effect::Loaded { source, request }),
                Outcome::Failed => effects.push(Effect::Failed { source, request }),
                Outcome::Cancelled => effects.push(Effect::Dropped { source, request }),
            }
        }
        self.attempt = None;
    }

    fn release(&mut self, id: AttemptId) {
        if self.attempt.is_some_and(|attempt| attempt.id == id) {
            self.attempt = None;
        }
    }

    /// Ends every waiting need for `reserve`, each told by `tell`.
    fn give_up(
        &mut self,
        reserve: Reserve,
        tell: fn(Source, RequestId) -> Effect,
        effects: &mut Vec<Effect>,
    ) {
        let affected: Vec<(Source, RequestId)> = self
            .needs
            .values()
            .filter(|need| need.reserve == reserve && !self.attached(need))
            .map(|need| (need.source, need.request))
            .collect();
        for (source, request) in affected {
            self.needs.remove(&source);
            effects.push(tell(source, request));
        }
    }

    /// A queued attempt that lost its last covered need, or that nothing
    /// shown waits for while an awaited need waits for another, is canceled once and remains
    /// issued until a matching finish. A started attempt loses interest
    /// without a queue cancel and keeps running.
    fn settle(&mut self, effects: &mut Vec<Effect>) {
        let Some(attempt) = self.attempt else {
            return;
        };
        if attempt.started || attempt.cancel_requested {
            return;
        }
        let covers = |need: &StoredNeed| attempt.covers(need.reserve, need.kind);
        let gives_way = self
            .needs
            .values()
            .any(|need| need.source.awaited() && !covers(need));
        if self
            .needs
            .values()
            .any(|need| covers(need) && (need.source.awaited() || !gives_way))
        {
            return;
        }
        if let Some(active) = &mut self.attempt {
            active.cancel_requested = true;
        }
        effects.push(Effect::Cancel {
            attempt: attempt.id,
        });
    }
}

/// What `event` does to the read needs and issued attempt.
pub fn update(state: &Reads, event: Event) -> Next<Reads, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    match event {
        Event::Need {
            source,
            request,
            reserve,
            kind,
            priority,
        } => next.set_need(source, request, reserve, kind, priority, &mut effects),
        Event::Cancel { source, request } => next.cancel(source, request, &mut effects),
        Event::Issue => next.issue(&mut effects),
        Event::Started { attempt } => next.started(attempt),
        Event::Finished { attempt, outcome } => next.finished(attempt, outcome, &mut effects),
        Event::Unavailable { reserve } => next.give_up(
            reserve,
            |source, request| Effect::Failed { source, request },
            &mut effects,
        ),
        Event::Vanished { reserve } => next.give_up(
            reserve,
            |source, request| Effect::Dropped { source, request },
            &mut effects,
        ),
        Event::Release { attempt } => next.release(attempt),
    }
    let mut done: Next<Reads, Effect> = if next == *state {
        stay()
    } else {
        to(next)
    };
    for effect in effects {
        done = done.run(effect);
    }
    done
}

fn key(reserve: Reserve) -> (u64, u64, u64) {
    (reserve.session, reserve.generation, reserve.id)
}

#[cfg(test)]
mod tests;
