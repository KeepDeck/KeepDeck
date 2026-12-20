//! The history memory-window policy for one Pane.
//!
//! The policy is a pure decision over exact facts supplied by its owner: the
//! exact protected tail at the current width, the one write slot's state, and
//! the compressed bodies resident in memory. It chooses one executable
//! release of an already written body first, then one oldest executable write
//! when the slot is ready and its bytes would leave the waiting allowance at
//! or below the 16 MiB limit, otherwise the minimal oldest contiguous trim
//! when the waiting bodies exceed the allowance, and waits when no such
//! action exists.
//!
//! Writing stopped by the full disk quota has a rule of its own
//! ([`FullQuota`]): the Pane drops its own oldest records, as few as free what
//! the quota lacks, and none when all it may drop frees less. One such cut is
//! made at a time: nothing more is trimmed until the records it dropped are
//! off the disk. Once one of them cannot be removed, none is made at all: the
//! next could free as little. Bodies over their allowance take no record along
//! meanwhile: the first of them may stand past the whole history on disk.
//!
//! A body is one identity with one cost and all held line ranges referencing
//! it. Several fragments share that identity and count its bytes once; if
//! any fragment touches the protected tail, the whole body is protected and
//! accounted separately. A retained, reference-less or temporarily
//! non-executable body is never offered for Write/Release repeatedly; a
//! trim counts only bodies whose complete reference coverage is trimmable.
//! A retained body outside the window is left out of the waiting allowance
//! until it is let go: no trim could free its bytes, so counting them would
//! only cut newer history in its place.
//!
//! One write body actually accepted into work may be temporarily above the
//! waiting allowance. Its bytes remain accounted until released; while busy
//! no second write is offered and no trim is made merely because that body is
//! above the allowance. If it is refused, it returns to the waiting allowance
//! in the next facts. The screen, fresh tail, crossing block, shared queue,
//! read caches and index remain counted separately.

use std::collections::BTreeMap;

use keepdeck_vt::{
    HeldRecords, LineNo, ProtectedTail, WindowBodyState, WindowBoundary, WindowWriteState,
};

/// Starting allowance for compressed bodies waiting outside the protected
/// window, per Pane. One body accepted into a write attempt may temporarily
/// be over this allowance. The screen, fresh tail, crossing block, shared
/// queue, read caches and index are counted separately.
pub const MAX_BEYOND_WINDOW_BYTES: u64 = 16 * 1024 * 1024;

/// Stable identity of one compressed body in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyId(pub u64);

/// One held line range referencing a compressed body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineRef {
    /// The first held line of the reference.
    pub first: LineNo,
    /// The last held line of the reference, inclusive.
    pub last: LineNo,
}

/// What the policy knows about a body's write state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyState {
    /// Packed in memory and not written to disk yet.
    Unwritten,
    /// Permanent preparation refusal (for example TooLarge); it stays
    /// resident and is counted, but cannot be written.
    TooLarge,
    /// Written to disk; compressed bytes are still resident in memory.
    Written,
}

/// One compressed body currently resident in memory. All fragments and live
/// references to the same identity are collected in one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    /// The body's stable identity.
    pub id: BodyId,
    /// Compressed body size in bytes; the same for every reference to `id`.
    pub bytes: u64,
    /// Whether the body can still be written, is permanently refused, or is
    /// already written.
    pub state: BodyState,
    /// All held line references to this body, including fragments of one
    /// record. A reference is never lost when several fragments name `id`.
    pub refs: Vec<LineRef>,
    /// A live reference outside those line references keeps the body
    /// resident. Its bytes still count in memory, but not against the waiting
    /// allowance: trimming cannot free it, and the policy does not select it
    /// for writing or release until the reference is gone.
    pub retained: bool,
    /// Whether the owner can execute the state-appropriate Write or Release
    /// on this body now. Temporary holds clear it. A temporarily
    /// non-executable body still counts in memory.
    pub executable: bool,
    /// Whether a logical trim may drop this body's complete reference
    /// coverage and count its bytes freed now. Shows, reads, spills,
    /// clips, retention and non-ready boundaries keep this false.
    pub trimmable: bool,
}

/// Why two facts for the same body identity cannot be reconciled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyConflict {
    /// The same identity was given two different costs.
    Bytes(BodyId),
    /// The same identity was given two different write states.
    State(BodyId),
}

/// The unique bodies of one decision, assembled by identity. Inserting a
/// fragment with the same identity merges its line ranges and never silently
/// drops a range; conflicting cost or state is returned as an error.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bodies {
    entries: BTreeMap<BodyId, Body>,
}

impl Bodies {
    /// An empty body collection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one body or merges one more fragment of an existing identity.
    /// Equal costs and states keep every reference range; retained is true
    /// if any fragment retains the body, executable is true only while
    /// every fragment remains executable, and trimmable only while every
    /// fragment remains trimmable.
    pub fn insert(&mut self, body: Body) -> Result<(), BodyConflict> {
        let id = body.id;
        match self.entries.get_mut(&id) {
            None => {
                self.entries.insert(id, body);
                Ok(())
            }
            Some(existing) => {
                if existing.bytes != body.bytes {
                    return Err(BodyConflict::Bytes(id));
                }
                if existing.state != body.state {
                    return Err(BodyConflict::State(id));
                }
                existing.refs.extend(body.refs);
                existing.retained |= body.retained;
                existing.executable &= body.executable;
                existing.trimmable &= body.trimmable;
                Ok(())
            }
        }
    }

    /// Builds a collection from bodies, merging shared identities and
    /// refusing conflicting costs or states.
    pub fn from_bodies(
        bodies: impl IntoIterator<Item = Body>,
    ) -> Result<Self, BodyConflict> {
        let mut assembled = Self::new();
        for body in bodies {
            assembled.insert(body)?;
        }
        Ok(assembled)
    }

    fn iter(&self) -> impl Iterator<Item = &Body> {
        self.entries.values()
    }
}

/// The state of the Pane's one write slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteState {
    /// One write attempt may be accepted now.
    Ready,
    /// One accepted body is in progress; no second write is offered while it
    /// remains busy. Its body is the one allowed temporarily above the
    /// waiting allowance.
    Busy(BodyId),
    /// The disk cannot accept a write now (paused, not open or otherwise
    /// unavailable).
    Unavailable,
}

/// The exact boundary fact needed before deciding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    /// The exact protected tail is known at the current width.
    Ready(ProtectedTail),
    /// Exact geometry for the tail is not ready; wait for its refinement.
    NotReady,
    /// A frame is open; the protected tail does not account for pending
    /// blocks, so no boundary decision is made.
    FrameOpen,
}

/// The exact memory accounting derived from the ready boundary and bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    /// All resident compressed bytes of bodies wholly outside the protected
    /// tail, including the one accepted in-flight body.
    pub beyond_window: u64,
    /// The portion of `beyond_window` belonging to the accepted in-flight
    /// body while the write slot is busy.
    pub in_flight: u64,
    /// The portion of `beyond_window` of the other bodies a reference outside
    /// the history keeps resident.
    pub retained: u64,
    /// Resident compressed bytes of bodies touching the protected tail,
    /// including the whole crossing block.
    pub protected: u64,
    /// The currently configured waiting allowance.
    pub limit: u64,
}

impl Memory {
    /// Compressed bytes outside the window that must fit the waiting
    /// allowance; the one accepted in-flight body and the retained ones are
    /// temporarily allowed above it and still remain counted in
    /// `beyond_window`.
    pub fn waiting(&self) -> u64 {
        self.beyond_window
            .saturating_sub(self.in_flight)
            .saturating_sub(self.retained)
    }

    /// Whether the waiting allowance is exceeded.
    pub fn over_limit(&self) -> bool {
        self.waiting() > self.limit
    }

    /// Waiting bytes beyond the allowance, zero when within it.
    pub fn excess(&self) -> u64 {
        self.waiting().saturating_sub(self.limit)
    }
}

/// What is known while writing is stopped by the full disk quota.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FullQuota {
    /// Records out of the history still take their space on the disk: what
    /// they free is not counted yet.
    Leaving,
    /// Some out of the history could not be removed from the disk: dropping
    /// more, of which these have lines held, may free nothing either.
    Stuck { held: HeldRecords },
    /// The quota lacks `bytes`, and these records have lines held.
    Missing { bytes: u64, held: HeldRecords },
}

/// All pure facts the policy decides on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// Exact protected tail readiness or the reason it is deferred.
    pub boundary: Boundary,
    /// Whether one write may start, one is already busy, or writes are
    /// unavailable now.
    pub write: WriteState,
    /// All compressed bodies currently resident in memory, assembled by
    /// unique identity with all their reference ranges.
    pub bodies: Bodies,
    /// Exclusive upper bound for a trim cut: `through < line` must hold.
    /// The first line of the oldest block that forbids trimming, or the
    /// clipped line; `None` when nothing forbids a cut.
    pub trim_before: Option<LineNo>,
    /// The disk quota stopped the writing; none when it did not.
    pub quota: Option<FullQuota>,
}

impl Facts {
    /// Facts with no bodies.
    pub fn new(boundary: Boundary, write: WriteState) -> Self {
        Self {
            boundary,
            write,
            bodies: Bodies::new(),
            trim_before: None,
            quota: None,
        }
    }

    /// Translates one Pane's gathered VT window facts into domain input.
    pub fn from_vt(facts: keepdeck_vt::WindowFacts) -> Self {
        let keepdeck_vt::WindowFacts {
            boundary,
            write,
            bodies,
            trim_before,
        } = facts;
        let boundary = match boundary {
            WindowBoundary::Ready(tail) => Boundary::Ready(tail),
            WindowBoundary::NotReady => Boundary::NotReady,
            WindowBoundary::FrameOpen => Boundary::FrameOpen,
        };
        let write = match write {
            WindowWriteState::Ready => WriteState::Ready,
            WindowWriteState::Busy(id) => WriteState::Busy(BodyId(id)),
            WindowWriteState::Unavailable => WriteState::Unavailable,
        };
        let bodies = bodies
            .into_iter()
            .map(|body| Body {
                id: BodyId(body.id),
                bytes: body.bytes,
                state: match body.state {
                    WindowBodyState::Unwritten => BodyState::Unwritten,
                    WindowBodyState::TooLarge => BodyState::TooLarge,
                    WindowBodyState::Written => BodyState::Written,
                },
                refs: body
                    .refs
                    .into_iter()
                    .map(|line| LineRef {
                        first: line.first,
                        last: line.last,
                    })
                    .collect(),
                retained: body.retained,
                executable: body.executable,
                trimmable: body.trimmable,
            })
            .collect::<Vec<_>>();
        let bodies = Bodies::from_bodies(bodies)
            .expect("VT window facts hold one state per body identity");
        Self {
            boundary,
            write,
            bodies,
            trim_before,
            quota: None,
        }
    }

    /// Exact memory classification for a ready boundary. `None` when the
    /// boundary is not ready or a frame is open.
    pub fn memory(&self) -> Option<Memory> {
        let Boundary::Ready(tail) = self.boundary else {
            return None;
        };
        let first = tail.first();
        let busy = match self.write {
            WriteState::Busy(id) => Some(id),
            WriteState::Ready | WriteState::Unavailable => None,
        };
        let mut beyond_window = 0u64;
        let mut in_flight = 0u64;
        let mut retained = 0u64;
        let mut protected = 0u64;
        for body in self.bodies.iter() {
            if outside(body, first) {
                beyond_window = beyond_window.saturating_add(body.bytes);
                if busy == Some(body.id) {
                    in_flight = in_flight.saturating_add(body.bytes);
                } else if body.retained {
                    retained = retained.saturating_add(body.bytes);
                }
            } else {
                protected = protected.saturating_add(body.bytes);
            }
        }
        Some(Memory {
            beyond_window,
            in_flight,
            retained,
            protected,
            limit: MAX_BEYOND_WINDOW_BYTES,
        })
    }
}

impl From<keepdeck_vt::WindowFacts> for Facts {
    fn from(facts: keepdeck_vt::WindowFacts) -> Self {
        Self::from_vt(facts)
    }
}

/// What the window policy decides the owner should do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// No action now: the boundary is not ready or a frame is open, the one
    /// write slot is unavailable or busy, or no executable action can reduce
    /// the waiting allowance without touching protected or immovable data.
    Wait,
    /// Release this executable written old body's compressed bytes.
    Release { body: BodyId },
    /// Start one write attempt for this executable unwritten old body.
    Write { body: BodyId },
    /// The waiting allowance is exceeded and ordinary unloading cannot help:
    /// trim the oldest contiguous history prefix through `through`
    /// (inclusive) and mark the history incomplete. Logical trimming does not
    /// itself release retained references or reduce counted memory.
    Trim {
        /// The last line of the oldest prefix to trim, inclusive.
        through: LineNo,
        /// The explicit incompleteness mark carried by the trim.
        incomplete: bool,
    },
    /// The disk quota is full: trim the oldest contiguous history prefix
    /// through `through` (inclusive), blocks a view shows included, whose
    /// records free what the quota lacks.
    MakeRoom { through: LineNo },
}

/// Decides the next action from exact facts.
///
/// Priority is: an executable release of a written old body; then, when the
/// slot is ready, one oldest executable write whose own bytes would leave
/// the waiting allowance at or below the limit (also when the waiting bytes
/// already fit); otherwise the minimal oldest contiguous trim when the
/// waiting bytes exceed the allowance and a cut before `trim_before` frees
/// enough; if no such cut reaches the excess, one executable Ready write
/// even when it alone is insufficient, otherwise Wait. A retained,
/// reference-less or temporarily non-executable body is never offered; a
/// trim counts only trimmable bodies once all their references lie inside
/// the cut. A retained body is excluded from the waiting allowance until it
/// is let go. A busy write body is excluded from the waiting allowance
/// only while it remains accepted; its bytes stay in `Memory::beyond_window`
/// until released, and are waiting again as soon as the next facts no longer
/// name it busy. While the disk quota is full, what follows a release is
/// [`make_room`]'s. The projection for a possible write changes only the
/// decision, never the accounted bytes before the write is actually accepted.
pub fn decide(facts: &Facts) -> Decision {
    let Boundary::Ready(tail) = facts.boundary else {
        return Decision::Wait;
    };
    let Some(memory) = facts.memory() else {
        return Decision::Wait;
    };
    let first = tail.first();
    let busy = match facts.write {
        WriteState::Busy(id) => Some(id),
        WriteState::Ready | WriteState::Unavailable => None,
    };
    let releasable = facts
        .bodies
        .iter()
        .filter(|body| executable_release(body, first))
        .min_by_key(|body| (oldest_line(body), body.id));
    if let Some(body) = releasable {
        return Decision::Release { body: body.id };
    }
    if let Some(quota) = &facts.quota {
        return make_room(facts, quota, first, &memory);
    }
    let writable = if facts.write == WriteState::Ready {
        facts
            .bodies
            .iter()
            .filter(|body| executable_write(body, first))
            .min_by_key(|body| (oldest_line(body), body.id))
    } else {
        None
    };
    if memory.over_limit() {
        if let Some(body) = writable {
            if memory.waiting().saturating_sub(body.bytes) <= memory.limit {
                return Decision::Write { body: body.id };
            }
        }
        if let Some(through) = trim_through(
            &facts.bodies,
            first,
            busy,
            facts.trim_before,
            memory.excess(),
        ) {
            return Decision::Trim {
                through,
                incomplete: true,
            };
        }
        if let Some(body) = writable {
            return Decision::Write { body: body.id };
        }
        return Decision::Wait;
    }
    if let Some(body) = writable {
        return Decision::Write { body: body.id };
    }
    Decision::Wait
}

/// What to drop while the disk quota is full: nothing until the records
/// dropped before are off the disk; then the fewest oldest records that free
/// what the quota lacks; and when those that may go free less, or records
/// cannot be removed, at most what the bodies over their allowance take
/// without a record.
fn make_room(
    facts: &Facts,
    quota: &FullQuota,
    first: Option<LineNo>,
    memory: &Memory,
) -> Decision {
    let held = match quota {
        FullQuota::Leaving => return Decision::Wait,
        FullQuota::Stuck { held } => held,
        FullQuota::Missing { bytes, held } => {
            let records = held.records.iter().map(|record| (record.last, record.bytes));
            if let Some(through) = prefix_freeing(records, first, held.trim_before, *bytes) {
                return Decision::MakeRoom { through };
            }
            held
        }
    };
    if !memory.over_limit() {
        return Decision::Wait;
    }
    trim_through(
        &facts.bodies,
        first,
        None,
        facts.trim_before,
        memory.excess(),
    )
    .filter(|&through| held.records.iter().all(|record| record.first > through))
    .map_or(Decision::Wait, |through| Decision::Trim {
        through,
        incomplete: true,
    })
}

/// A written old body whose release can be executed now.
fn executable_release(body: &Body, first: Option<LineNo>) -> bool {
    body.state == BodyState::Written
        && body.executable
        && !body.retained
        && !body.refs.is_empty()
        && outside(body, first)
}

/// An unwritten old body whose write can be executed now.
fn executable_write(body: &Body, first: Option<LineNo>) -> bool {
    body.state == BodyState::Unwritten
        && body.executable
        && !body.retained
        && !body.refs.is_empty()
        && outside(body, first)
}

/// Whether every reference to `body` is strictly older than the first
/// protected line. A body with no line references is outside the window and
/// counts as immovable resident memory.
fn outside(body: &Body, first: Option<LineNo>) -> bool {
    first.is_none_or(|first| body.refs.iter().all(|line| line.last < first))
}

/// The oldest held line referencing `body`, used to order candidates.
fn oldest_line(body: &Body) -> LineNo {
    body.refs
        .iter()
        .map(|line| line.first)
        .min()
        .unwrap_or(LineNo(u64::MAX))
}

/// The earliest contiguous prefix end whose complete removable bodies cover
/// at least `excess` waiting bytes. A body is counted only when it is
/// outside the window, trimmable, not retained, has references, is not the
/// busy in-flight body, and every reference lies inside the prefix. Cuts at
/// or past `trim_before` are never returned.
fn trim_through(
    bodies: &Bodies,
    first: Option<LineNo>,
    busy: Option<BodyId>,
    trim_before: Option<LineNo>,
    excess: u64,
) -> Option<LineNo> {
    if excess == 0 {
        return bodies
            .iter()
            .filter(|body| outside(body, first))
            .flat_map(|body| body.refs.iter().map(|line| line.last))
            .filter(|last| trim_before.is_none_or(|barrier| *last < barrier))
            .min();
    }
    let freed = bodies
        .iter()
        .filter(|body| busy != Some(body.id) && !body.retained && body.trimmable)
        .filter_map(|body| {
            let last = body.refs.iter().map(|line| line.last).max()?;
            Some((last, body.bytes))
        });
    prefix_freeing(freed, first, trim_before, excess)
}

/// The earliest prefix end that frees at least `needed` bytes, each of `ends`
/// freeing its bytes once the prefix reaches its line. None reaches the
/// protected line `first` or the barrier `trim_before`.
fn prefix_freeing(
    ends: impl Iterator<Item = (LineNo, u64)>,
    first: Option<LineNo>,
    trim_before: Option<LineNo>,
    needed: u64,
) -> Option<LineNo> {
    let mut cuts: Vec<(LineNo, u64)> = ends
        .filter(|(last, _)| first.is_none_or(|first| *last < first))
        .filter(|(last, _)| trim_before.is_none_or(|barrier| *last < barrier))
        .collect();
    cuts.sort_unstable_by_key(|(last, _)| *last);
    let mut freed = 0u64;
    let mut index = 0usize;
    while index < cuts.len() {
        let through = cuts[index].0;
        while index < cuts.len() && cuts[index].0 == through {
            freed = freed.saturating_add(cuts[index].1);
            index += 1;
        }
        if freed >= needed {
            return Some(through);
        }
    }
    None
}
