//! The history memory-window policy for one Pane.
//!
//! The policy is a pure decision over exact facts supplied by its owner: the
//! exact protected tail at the current width, the one write slot's state, and
//! the bodies of closed blocks resident in memory, packed or not yet. It
//! chooses one executable release of an already written body first, then one
//! oldest executable write when the slot is ready and its bytes would leave
//! the waiting allowance at or below its limit, otherwise the minimal oldest
//! contiguous trim when the waiting bodies exceed the allowance for too long,
//! and waits when no such action exists.
//!
//! Nothing is dropped for memory's sake the moment the allowance is exceeded:
//! the packing and the writing go on for a while, as long as they get anywhere
//! ([`overload`]). Once they do not, the bodies may be trimmed, but with no
//! record on disk taken along: they stand past the history written before
//! them, all of which would go for what may be a short delay. So they may grow
//! over the allowance while the disk is slow or stopped, up to a second limit,
//! the last one. Past that the oldest history goes, on disk or not, as little
//! as brings the bodies back to the allowance, and no read or write out is
//! waited for ([`Decision::Evict`]): what is left is still the newest history,
//! with no gap. Past a third limit it goes at once, whatever progress is made.
//!
//! Writing stopped for a known want of room has a rule of its own
//! ([`NoRoom`]): the Pane drops its own oldest records, as few as free what is
//! missing, and none when all it may drop frees less. For the quota it does so
//! at once, as only its terminals free it; for the disk, which others fill and
//! free as well, only once the waiting bodies exceed the allowance. One such
//! cut is made at a time: nothing more is trimmed, short of an eviction,
//! until the records it dropped are off the disk. If only a copy still keeps
//! them there, it is given up once the allowance is exceeded.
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

pub mod overload;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use keepdeck_vt::{
    HeldRecords, LineNo, ProtectedTail, WindowBodyState, WindowBoundary, WindowWriteState,
};

/// What a cleanup the person asks for may drop of one history at the
/// protected tail it was decided at: the oldest contiguous prefix whose held
/// blocks all have their records on disk, each record whole, strictly before
/// the protected tail and the first block in memory alone (or one a spill
/// holds). Applied later, it goes no further: the owner keeps `through` for
/// the generation it was decided for, and a tail moved since makes it stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clearing {
    /// The last line of the prefix to drop, inclusive; none when nothing may
    /// go, as when the oldest held block is in memory alone.
    pub through: Option<LineNo>,
    /// Whole records on disk stay before the protected tail beyond the
    /// barrier, with nothing in memory alone dropped for them: the cleanup
    /// leaves them. Neither the tail itself nor having no record says so.
    pub kept: bool,
}

/// What a cleanup may drop of the history whose held records are `held`, at
/// the protected tail `tail`: one walk over the records, the oldest first.
/// The screen, the window's rows and the block crossing them are in the tail
/// and stay; nothing that is in memory alone goes.
pub fn clearing(tail: ProtectedTail, held: &HeldRecords) -> Clearing {
    let protected = tail.first();
    let limit = protected.into_iter().chain(held.first_unrecorded).min();
    let below = |line: LineNo, bound: Option<LineNo>| bound.is_none_or(|bound| line < bound);
    let mut through = None;
    // The newest last line of the records met so far: a cut there splits no
    // record, once the next record begins after it.
    let mut reach: Option<LineNo> = None;
    let mut newest_before_tail: Option<LineNo> = None;
    for record in &held.records {
        if let Some(end) = reach {
            if record.first > end && below(end, limit) {
                through = Some(end);
            }
        }
        reach = Some(reach.map_or(record.last, |end| end.max(record.last)));
        if below(record.last, protected) {
            newest_before_tail =
                Some(newest_before_tail.map_or(record.last, |end| end.max(record.last)));
        }
    }
    if let Some(end) = reach.filter(|end| below(*end, limit)) {
        through = Some(end);
    }
    let kept = newest_before_tail.is_some_and(|end| through.is_none_or(|cut| end > cut));
    Clearing { through, kept }
}

/// The VT counts displayed rows and keeps the entire crossing block.
pub const fn history_window_rows(screen_rows: usize) -> usize {
    screen_rows.saturating_mul(5)
}

/// Manual cleanup retains at least this much recent history even on disk.
pub const CLEANUP_ROWS: usize = 5_000;

/// Starting allowance for the bodies waiting outside the protected window, per
/// Pane. One body accepted into a write attempt may temporarily be over this
/// allowance. The screen, fresh tail, crossing block, shared queue, read
/// caches and index are counted separately.
pub const MAX_BEYOND_WINDOW_BYTES: u64 = 16 * 1024 * 1024;

/// What the same bodies may stay over only while they make progress: the
/// wait for it ([`overload`]) is the one that began at their allowance.
/// Provisional until the measurements of stage 05 tune it.
pub const LAST_BEYOND_WINDOW_BYTES: u64 = 24 * 1024 * 1024;

/// What the same bodies may not be over at all, whatever progress they make.
/// Provisional as well.
pub const MOST_BEYOND_WINDOW_BYTES: u64 = 64 * 1024 * 1024;

/// What the same bodies, the one being written included, come down to before
/// output held back at their allowance is let in again ([`intake`]).
/// Provisional as well.
pub const RESUME_BEYOND_WINDOW_BYTES: u64 = 8 * 1024 * 1024;

/// Stable identity of one body in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyId(pub u64);

/// One held line range referencing a body.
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
    /// Its block is closed, but it is not packed yet: there is nothing to
    /// write.
    Unpacked,
    /// Packed in memory and not written to disk yet.
    Unwritten,
    /// Permanent preparation refusal (for example TooLarge); it stays
    /// resident and is counted, but cannot be written.
    TooLarge,
    /// Written to disk; compressed bytes are still resident in memory.
    Written,
}

/// One body currently resident in memory. All fragments and live references
/// to the same identity are collected in one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    /// The body's stable identity.
    pub id: BodyId,
    /// Its size in bytes as it is kept, packed or not yet; the same for every
    /// reference to `id`.
    pub bytes: u64,
    /// Whether the body is still to be packed, can still be written, is
    /// permanently refused, or is already written.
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

    fn get(&self, id: BodyId) -> Option<&Body> {
        self.entries.get(&id)
    }

    /// Takes the body `id` out, every reference of it.
    fn remove(&mut self, id: BodyId) {
        self.entries.remove(&id);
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
    /// All resident bytes of bodies wholly outside the protected
    /// tail, including the one accepted in-flight body.
    pub beyond_window: u64,
    /// The portion of `beyond_window` belonging to the accepted in-flight
    /// body while the write slot is busy.
    pub in_flight: u64,
    /// The portion of `beyond_window` of the other bodies a reference outside
    /// the history keeps resident.
    pub retained: u64,
    /// Resident bytes of bodies touching the protected tail,
    /// including the whole crossing block.
    pub protected: u64,
    /// The currently configured waiting allowance.
    pub limit: u64,
    /// What the waiting bytes may stay over only while they make progress.
    pub last: u64,
    /// What the waiting bytes may not be over at all.
    pub most: u64,
}

impl Memory {
    /// Bytes outside the window that must fit the waiting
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

    /// Whether the last limit is exceeded.
    pub fn over_last(&self) -> bool {
        self.waiting() > self.last
    }

    /// Whether the third limit is exceeded, which no progress excuses.
    pub fn over_most(&self) -> bool {
        self.waiting() > self.most
    }

    /// The waiting bytes with the body being written, which waits again if
    /// that fails.
    fn pending(&self) -> u64 {
        self.waiting().saturating_add(self.in_flight)
    }

    /// Whether the allowance is exceeded with the body being written: a write
    /// tried in vain ends no overload.
    pub fn overloaded(&self) -> bool {
        self.pending() > self.limit
    }

    /// Waiting bytes beyond the allowance, zero when within it.
    pub fn excess(&self) -> u64 {
        self.waiting().saturating_sub(self.limit)
    }
}

/// Where the room is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    /// In the quota all terminals share.
    Quota,
    /// On the disk.
    Disk,
}

/// What is known while writing is stopped for a want of room told in bytes,
/// and dropping records may give it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRoom {
    /// Records out of the history still take their space on the disk: what
    /// they free is not counted yet. A copy alone keeps them all when `kept`.
    Leaving { kept: bool },
    /// `room` lacks `bytes`, which the fewest oldest records free once the
    /// history goes through `through`: none when those that may go free less,
    /// or it is too early to drop any ([`NoRoom::missing`]).
    Missing {
        room: Room,
        bytes: u64,
        through: Option<LineNo>,
    },
}

impl NoRoom {
    /// `room` lacks `bytes` while the bodies take `memory`, told at a ready
    /// boundary alone, and `first` is the oldest protected line. `ends` are
    /// the records that may go, in the order of their last lines: that line
    /// and the bytes each frees. They are asked for only when some are to go,
    /// and no further than frees the bytes: the disk others free as well, so
    /// for it none goes before the allowance is exceeded.
    pub fn missing(
        room: Room,
        bytes: u64,
        memory: Option<Memory>,
        first: Option<LineNo>,
        ends: impl IntoIterator<Item = (LineNo, u64)>,
    ) -> Self {
        let due = memory.is_some_and(|memory| match room {
            Room::Quota => true,
            Room::Disk => memory.over_limit(),
        });
        let through = if due {
            prefix_freeing(ends, first, None, bytes)
        } else {
            None
        };
        Self::Missing {
            room,
            bytes,
            through,
        }
    }
}

/// All pure facts the policy decides on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// Exact protected tail readiness or the reason it is deferred.
    pub boundary: Boundary,
    /// Whether one write may start, one is already busy, or writes are
    /// unavailable now.
    pub write: WriteState,
    /// All bodies of closed blocks currently resident in memory, assembled by
    /// unique identity with all their reference ranges.
    pub bodies: Bodies,
    /// Exclusive upper bound for a trim cut: `through < line` must hold.
    /// The first line of the oldest block that forbids trimming, or the
    /// clipped line; `None` when nothing forbids a cut.
    pub trim_before: Option<LineNo>,
    /// The first line of the oldest record on disk: a trim for memory's sake
    /// ends before it. `None` when no line held has one.
    pub first_recorded: Option<LineNo>,
    /// Writing is stopped for this want of room; none when it is not, or
    /// when dropping history would not help.
    pub room: Option<NoRoom>,
    /// The bodies were over their allowance long enough with no progress
    /// ([`overload::Overload::overdue`]).
    pub overdue: bool,
}

impl Facts {
    /// Facts with no bodies.
    pub fn new(boundary: Boundary, write: WriteState) -> Self {
        Self {
            boundary,
            write,
            bodies: Bodies::new(),
            trim_before: None,
            first_recorded: None,
            room: None,
            overdue: false,
        }
    }

    /// Translates one Pane's gathered VT window facts into domain input.
    pub fn from_vt(facts: keepdeck_vt::WindowFacts) -> Self {
        let keepdeck_vt::WindowFacts {
            boundary,
            write,
            bodies,
            trim_before,
            first_recorded,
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
                    WindowBodyState::Unpacked => BodyState::Unpacked,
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
            first_recorded,
            room: None,
            overdue: false,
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
            last: LAST_BEYOND_WINDOW_BYTES,
            most: MOST_BEYOND_WINDOW_BYTES,
        })
    }

    /// The same facts once `body`'s release, decided on them, was applied:
    /// its bytes are resident no more, and nothing else a release changes is
    /// among them — its lines, records and the protected tail stay.
    pub fn released(&mut self, body: BodyId) {
        self.bodies.remove(body);
    }

    /// What is left to write once `writing`, the write chosen by these facts
    /// or found under way in them, is done. None at no ready boundary, and
    /// while something else holds a body outside the window: when it lets go
    /// is told by facts gathered anew alone.
    pub fn backlog(&self, writing: BodyId) -> Option<Backlog> {
        let Boundary::Ready(tail) = self.boundary else {
            return None;
        };
        let memory = self.memory().filter(|memory| memory.retained == 0)?;
        let first = tail.first();
        let writing = self.bodies.get(writing).map(Queued::of)?;
        let mut next: Vec<Queued> = self
            .bodies
            .iter()
            .filter(|body| body.id != writing.body && executable_write(body, first))
            .map(Queued::of)
            .collect();
        next.sort_unstable_by_key(|body| std::cmp::Reverse((body.first, body.body)));
        Some(Backlog {
            protected: first,
            memory: Memory {
                in_flight: writing.bytes,
                ..memory
            },
            writing,
            next,
        })
    }
}

/// The bodies some facts left to write, kept while their write is out: its
/// answer has the body written let go of and the next one written, at the cost
/// of those two bodies however many wait, with no facts gathered.
///
/// It knows nothing of what came since those facts, so it goes for no more
/// than an output's change may wait to be looked at, and tells only the next
/// write: a cut is decided on facts gathered anew. The owner of the bodies
/// checks each it is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlog {
    /// The first protected line of the facts.
    protected: Option<LineNo>,
    /// The memory they counted, less the bodies let go of since.
    memory: Memory,
    writing: Queued,
    /// The writes that may follow, the oldest last.
    next: Vec<Queued>,
}

/// One body of a [`Backlog`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Queued {
    /// Its oldest held line.
    first: LineNo,
    body: BodyId,
    bytes: u64,
}

impl Queued {
    fn of(body: &Body) -> Self {
        Self {
            first: oldest_line(body),
            body: body.id,
            bytes: body.bytes,
        }
    }
}

impl Backlog {
    /// The body being written and its oldest held line.
    pub fn writing(&self) -> (BodyId, LineNo) {
        (self.writing.body, self.writing.first)
    }

    /// The bodies' memory with that one in flight: at least what is there,
    /// but for the lines the history's limit took since.
    pub fn memory(&self) -> Memory {
        self.memory
    }

    /// Whether every body of it is still outside the window now that the
    /// protected tail is `tail`.
    pub fn outside(&self, tail: ProtectedTail) -> bool {
        tail.first() >= self.protected
    }

    /// Whether the protected boundary is unchanged. The caller must also
    /// rule out changes to the bodies before using this as an exact sum.
    pub fn whole(&self, tail: ProtectedTail) -> bool {
        tail.first() == self.protected
    }

    /// The backlog once the body written was let go of and the next one is
    /// being written. None when that write is not for it to tell: none is
    /// left, or so much waits that the oldest history may have to go.
    pub fn released(mut self) -> Option<Self> {
        self.memory.beyond_window =
            self.memory.beyond_window.saturating_sub(self.writing.bytes);
        self.memory.in_flight = 0;
        if self.memory.over_most() {
            return None;
        }
        self.writing = self.next.pop()?;
        self.memory.in_flight = self.writing.bytes;
        Some(self)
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
    /// Release this executable written old body's compressed bytes. `first`
    /// is its oldest held line, where the owner finds the body by number.
    Release { body: BodyId, first: LineNo },
    /// Start one write attempt for this executable unwritten old body.
    /// `first` is its oldest held line, where the owner finds the body by
    /// number.
    Write { body: BodyId, first: LineNo },
    /// The waiting allowance is exceeded for too long and ordinary unloading
    /// cannot help: trim the oldest contiguous history prefix through
    /// `through` (inclusive), which has no record on disk, and mark the
    /// history incomplete. Logical trimming does not itself release retained
    /// references or reduce counted memory.
    Trim {
        /// The last line of the oldest prefix to trim, inclusive.
        through: LineNo,
        /// The explicit incompleteness mark carried by the trim.
        incomplete: bool,
    },
    /// There is no room to write: trim the oldest contiguous history prefix
    /// through `through` (inclusive), blocks a view shows included, whose
    /// records free what is missing.
    MakeRoom { through: LineNo },
    /// There is no room to write, and only the copy being made keeps the
    /// records dropped for it on the disk: give the copy up.
    EndCopy,
    /// The last limit is exceeded, the allowance for too long, or the third
    /// limit is: drop the oldest contiguous history prefix through `through`
    /// (inclusive), whatever holds it, records on disk included, and mark the
    /// history incomplete.
    Evict { through: LineNo },
}

/// What the facts tell the overload's machine of the Pane's output, to be held
/// back or let in: their write slot, and the memory [`Facts::memory`] counted
/// of them. Between the two limits it is nothing, and the output stays as it
/// is. A slot busy is no reason of its own, for either.
pub fn intake(write: WriteState, memory: Option<Memory>) -> Option<overload::Event> {
    let memory = match (write, memory) {
        (WriteState::Unavailable, _) | (_, None) => return Some(overload::Event::Hindered),
        (WriteState::Ready | WriteState::Busy(_), Some(memory)) => memory,
    };
    if memory.overloaded() {
        Some(overload::Event::Crowded)
    } else if memory.pending() <= RESUME_BEYOND_WINDOW_BYTES {
        Some(overload::Event::Drained)
    } else {
        None
    }
}

/// Decides the next action from exact facts.
///
/// Priority is: an executable release of a written old body; then, past the
/// last limit once the overload is overdue, or past the third one, the
/// eviction that brings the waiting bytes back to the allowance, unless one
/// write accepted would bring them within the last limit; then what
/// [`make_room`] says while room is missing; then, once the overload is
/// overdue, the minimal oldest contiguous trim when the waiting bytes exceed
/// the allowance and a cut before `trim_before` and `first_recorded` frees
/// enough, unless one write accepted would bring them within the allowance;
/// then, when the slot is ready, one oldest executable write, even when it
/// alone is insufficient; otherwise Wait. A retained,
/// reference-less or temporarily non-executable body is never offered; a
/// trim counts only trimmable bodies once all their references lie inside
/// the cut. A retained body is excluded from the waiting allowance until it
/// is let go. A busy write body is excluded from the waiting allowance
/// only while it remains accepted; its bytes stay in `Memory::beyond_window`
/// until released, and are waiting again as soon as the next facts no longer
/// name it busy. The projection for a possible write changes only the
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
        return Decision::Release {
            body: body.id,
            first: oldest_line(body),
        };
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
    let enough = |most: u64| {
        writable.filter(|body| memory.waiting().saturating_sub(body.bytes) <= most)
    };
    if memory.over_most() || (facts.overdue && memory.over_last()) {
        if let Some(body) = enough(memory.last) {
            return Decision::Write {
                body: body.id,
                first: oldest_line(body),
            };
        }
        return evict_through(&facts.bodies, first, busy, memory.excess())
            .map_or(Decision::Wait, |through| Decision::Evict { through });
    }
    if let Some(room) = &facts.room {
        if let Some(decision) = make_room(room, &memory) {
            return decision;
        }
    }
    if facts.overdue && memory.over_limit() {
        if let Some(body) = enough(memory.limit) {
            return Decision::Write {
                body: body.id,
                first: oldest_line(body),
            };
        }
        let barrier = facts.trim_before.into_iter().chain(facts.first_recorded).min();
        if let Some(through) =
            trim_through(&facts.bodies, first, busy, barrier, memory.excess())
        {
            return Decision::Trim {
                through,
                incomplete: true,
            };
        }
    }
    if let Some(body) = writable {
        return Decision::Write {
            body: body.id,
            first: oldest_line(body),
        };
    }
    Decision::Wait
}

/// What to do about the room missing: nothing until the records dropped
/// before are off the disk, but to give up the copy that alone keeps them
/// there once the allowance is exceeded; then drop the records that free what
/// is missing. None when [`NoRoom::missing`] found none to drop: what memory
/// takes decides.
fn make_room(room: &NoRoom, memory: &Memory) -> Option<Decision> {
    match room {
        NoRoom::Leaving { kept: true } if memory.over_limit() => Some(Decision::EndCopy),
        NoRoom::Leaving { .. } => Some(Decision::Wait),
        NoRoom::Missing { through, .. } => {
            through.map(|through| Decision::MakeRoom { through })
        }
    }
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

/// What follows a release applied in the same turn, on the facts it was
/// decided on, [`released`](Facts::released) of its body: the write the
/// policy decides on them, if that is its decision. Any other — another
/// release first among them — waits for the facts gathered anew, so nothing
/// else is done on these.
pub fn after_release(facts: &Facts) -> Option<(BodyId, LineNo)> {
    match decide(facts) {
        Decision::Write { body, first } => Some((body, first)),
        _ => None,
    }
}

/// The oldest held line referencing `body`, used to order candidates.
fn oldest_line(body: &Body) -> LineNo {
    body.refs
        .iter()
        .map(|line| line.first)
        .min()
        .unwrap_or(LineNo(u64::MAX))
}

/// Whether the bytes of `body`, outside the window, are among those that wait.
fn waits(body: &Body, busy: Option<BodyId>) -> bool {
    busy != Some(body.id) && !body.retained
}

/// The newest held line referencing `body`: once it goes, the body goes.
fn newest_line(body: &Body) -> Option<LineNo> {
    body.refs.iter().map(|line| line.last).max()
}

/// The earliest prefix end that takes at least `excess` waiting bytes out of
/// the history, whatever holds its lines.
fn evict_through(
    bodies: &Bodies,
    first: Option<LineNo>,
    busy: Option<BodyId>,
    excess: u64,
) -> Option<LineNo> {
    let freed = bodies
        .iter()
        .filter(|body| waits(body, busy))
        .filter_map(|body| Some((newest_line(body)?, body.bytes)));
    prefix_freeing(in_order(freed), first, None, excess)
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
    let freed = bodies
        .iter()
        .filter(|body| waits(body, busy) && body.trimmable)
        .filter_map(|body| Some((newest_line(body)?, body.bytes)));
    prefix_freeing(in_order(freed), first, trim_before, excess)
}

/// `ends` in the order of their lines, as [`prefix_freeing`] takes them.
fn in_order(ends: impl Iterator<Item = (LineNo, u64)>) -> Vec<(LineNo, u64)> {
    let mut ends: Vec<_> = ends.collect();
    ends.sort_unstable_by_key(|(last, _)| *last);
    ends
}

/// The earliest prefix end that frees at least `needed` bytes, each of `ends`,
/// in the order of their lines, freeing its bytes once the prefix reaches its
/// line. None reaches the protected line `first` or the barrier `trim_before`,
/// and none is asked for past the one that is enough.
fn prefix_freeing(
    ends: impl IntoIterator<Item = (LineNo, u64)>,
    first: Option<LineNo>,
    trim_before: Option<LineNo>,
    needed: u64,
) -> Option<LineNo> {
    let bound = first.into_iter().chain(trim_before).min();
    let mut freed = 0u64;
    ends.into_iter()
        .take_while(|(last, _)| bound.is_none_or(|bound| *last < bound))
        .find_map(|(last, bytes)| {
            freed = freed.saturating_add(bytes);
            (freed >= needed).then_some(last)
        })
}
