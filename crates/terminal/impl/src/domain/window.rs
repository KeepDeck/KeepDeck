//! The history memory-window policy for one Pane.
//!
//! The policy is a pure decision over exact facts supplied by its owner: the
//! exact protected tail at the current width, the compressed bodies resident
//! in memory, and whether the disk can accept a write now. It chooses old
//! blocks for ordinary unloading (writing an unwritten body or releasing an
//! already written one) and, only when ordinary unloading cannot keep the
//! beyond-window compressed bodies within the starting allowance, the oldest
//! contiguous prefix to trim with the incomplete mark.
//!
//! Bodies are counted once by their identity: a body referenced by several
//! fragments or retained by another live reference still occupies its bytes
//! once. A body crossing into the protected tail is protected whole and is
//! accounted separately, never trimmed or unloaded by this decision. A
//! logical trim is only a decision: it does not release retained references
//! or reduce the counted memory until the owner executes the release.

use std::collections::BTreeSet;

use keepdeck_vt::{LineNo, ProtectedTail};

/// Starting allowance for compressed bodies outside the protected window,
/// per Pane. The screen, fresh tail, crossing block, shared queue, read
/// caches and index are counted separately.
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

/// What the policy knows about an unwritten or retained body's write state.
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

/// One compressed body currently resident in memory, with all held line
/// references to it. The body's bytes are counted once however many
/// references it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    /// The body's stable identity.
    pub id: BodyId,
    /// Compressed body size in bytes.
    pub bytes: u64,
    /// Whether the body can still be written, is permanently refused, or is
    /// already written.
    pub state: BodyState,
    /// Held line references to this body, including fragments of one record.
    pub refs: Vec<LineRef>,
    /// A live reference outside those line references keeps the body
    /// resident. Its bytes still count, but trimming cannot free it and the
    /// policy does not select it for writing or release until the reference
    /// is gone.
    pub retained: bool,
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
    /// Resident compressed bytes of bodies wholly outside the protected tail.
    pub beyond_window: u64,
    /// Resident compressed bytes of bodies touching the protected tail,
    /// including the whole crossing block.
    pub protected: u64,
    /// The currently configured beyond-window allowance.
    pub limit: u64,
}

impl Memory {
    /// Whether the beyond-window allowance is exceeded.
    pub fn over_limit(&self) -> bool {
        self.beyond_window > self.limit
    }

    /// Bytes beyond the allowance, zero when within it.
    pub fn excess(&self) -> u64 {
        self.beyond_window.saturating_sub(self.limit)
    }
}

/// All pure facts the policy decides on.
pub struct Facts<'a> {
    /// Exact protected tail readiness or the reason it is deferred.
    pub boundary: Boundary,
    /// Whether disk work may be attempted now; a paused or unavailable disk
    /// makes unwritten bodies wait within the allowance.
    pub disk_available: bool,
    /// All compressed bodies currently resident in memory, each identity once.
    pub bodies: &'a [Body],
}

impl Facts<'_> {
    /// Exact memory classification for a ready boundary. `None` when the
    /// boundary is not ready or a frame is open.
    pub fn memory(&self) -> Option<Memory> {
        let Boundary::Ready(tail) = self.boundary else {
            return None;
        };
        let first = tail.first();
        let mut beyond_window = 0u64;
        let mut protected = 0u64;
        for body in self.bodies {
            if outside(body, first) {
                beyond_window = beyond_window.saturating_add(body.bytes);
            } else {
                protected = protected.saturating_add(body.bytes);
            }
        }
        Some(Memory {
            beyond_window,
            protected,
            limit: MAX_BEYOND_WINDOW_BYTES,
        })
    }
}

/// What the window policy decides the owner should do next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// No action now: the boundary is not ready or a frame is open, there is
    /// nothing suitable to unload, or the allowance cannot be met by any
    /// available action without trimming protected or immovable memory.
    Wait,
    /// Ordinary unloading is available for these old bodies, oldest first in
    /// each list. Written bodies may be released; unwritten bodies may be
    /// written when the disk is available.
    Unload {
        /// Old written bodies that may be released now.
        release: Vec<BodyId>,
        /// Old unwritten bodies that may be written now.
        write: Vec<BodyId>,
    },
    /// Ordinary unloading is exhausted and the allowance is exceeded: trim
    /// the oldest contiguous history prefix through `through` (inclusive)
    /// and mark the history incomplete. Logical trimming does not itself
    /// release retained references or reduce counted memory.
    Trim {
        /// The last line of the oldest prefix to trim, inclusive.
        through: LineNo,
        /// The explicit incompleteness mark carried by the trim.
        incomplete: bool,
    },
}

/// Decides the next action from exact facts.
///
/// Ordinary unloading is chosen first while any suitable old body remains.
/// Only when none remains and the beyond-window compressed bytes exceed the
/// allowance may the oldest contiguous prefix be trimmed. A body is counted
/// as freed by that prefix only when it is not retained and every line
/// reference to it lies inside the prefix; a remaining Arc or reference is
/// not mistaken for freed memory.
pub fn decide(facts: &Facts<'_>) -> Decision {
    let Boundary::Ready(tail) = facts.boundary else {
        return Decision::Wait;
    };
    let Some(memory) = facts.memory() else {
        return Decision::Wait;
    };
    let first = tail.first();
    let mut release: Vec<(LineNo, BodyId)> = Vec::new();
    let mut write: Vec<(LineNo, BodyId)> = Vec::new();
    for body in facts.bodies {
        if body.retained || !outside(body, first) {
            continue;
        }
        let key = oldest_line(body);
        match body.state {
            BodyState::Written => release.push((key, body.id)),
            BodyState::Unwritten if facts.disk_available => write.push((key, body.id)),
            BodyState::Unwritten | BodyState::TooLarge => {}
        }
    }
    release.sort_unstable();
    write.sort_unstable();
    if !release.is_empty() || !write.is_empty() {
        return Decision::Unload {
            release: release.into_iter().map(|(_, id)| id).collect(),
            write: write.into_iter().map(|(_, id)| id).collect(),
        };
    }
    if !memory.over_limit() {
        return Decision::Wait;
    }
    let Some(through) = trim_through(facts.bodies, first, memory.excess()) else {
        return Decision::Wait;
    };
    Decision::Trim {
        through,
        incomplete: true,
    }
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

/// The earliest contiguous prefix end whose complete non-retained bodies
/// cover at least `excess` bytes. A body with any remaining reference or a
/// retained reference is never counted as freed.
fn trim_through(bodies: &[Body], first: Option<LineNo>, excess: u64) -> Option<LineNo> {
    let mut cuts: BTreeSet<LineNo> = BTreeSet::new();
    for body in bodies {
        if !outside(body, first) {
            continue;
        }
        for line in &body.refs {
            cuts.insert(line.last);
        }
    }
    for cut in cuts {
        let mut freed = 0u64;
        for body in bodies {
            if body.retained || body.refs.is_empty() || !outside(body, first) {
                continue;
            }
            if body.refs.iter().all(|line| line.last <= cut) {
                freed = freed.saturating_add(body.bytes);
            }
        }
        if freed >= excess {
            return Some(cut);
        }
    }
    None
}
