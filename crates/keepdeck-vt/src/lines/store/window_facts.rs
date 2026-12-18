//! Per-pane facts for the history memory-window policy.

use std::collections::HashMap;
use std::sync::Arc;

use super::super::LineNo;
use super::{clipped_end, LineStore, ProtectedTail};

/// The exact boundary status reported to the window policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowBoundary {
    /// The protected tail is exact at the store's width.
    Ready(ProtectedTail),
    /// The boundary cannot be exact yet (unsettled width, a trimmed head
    /// waiting for its forms, or missing exact geometry).
    NotReady,
    /// A frame is open and its pending lines are not in the boundary.
    FrameOpen,
}

/// The Pane's one write slot as seen by VT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowWriteState {
    /// No write is in flight and VT can take one.
    Ready,
    /// One write is actually accepted and its body is in progress.
    Busy(u64),
    /// VT cannot accept a write now (open frame, or a refusal awaiting its
    /// return to `refuse_spill`). The owner uses `Unavailable` for a paused
    /// or closed disk as well.
    Unavailable,
}

/// What is known about one resident compressed body's write state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowBodyState {
    /// A packed plain body not yet written to disk and not refused.
    Unwritten,
    /// Permanently refused preparation; it stays resident and counted.
    TooLarge,
    /// Written to disk; compressed bytes are still resident in memory.
    Written,
}

/// One held line interval referencing a compressed body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowLineRef {
    pub first: LineNo,
    pub last: LineNo,
}

/// One compressed body resident in memory, with all its held intervals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowBody {
    /// Stable record/block identity (`made`), shared by all its fragments.
    pub id: u64,
    /// Compressed body size in bytes, counted once per id.
    pub bytes: u64,
    /// Whether the body is unwritten, permanently refused, or written.
    pub state: WindowBodyState,
    /// Intervals of every held fragment referencing this body.
    pub refs: Vec<WindowLineRef>,
    /// Whether a live reference outside the fragments' own body owners keeps
    /// the body resident.
    pub retained: bool,
    /// Whether the relevant action on the body can execute now. Any unit in
    /// the held fragments keeps it false until stepwise width recount exists;
    /// temporary read, window, clip, pending-frame and refused-write holds
    /// also clear it.
    pub executable: bool,
    /// Whether a trim may drop this body's complete line coverage and count
    /// its bytes freed now. Units forbid Write and Release, not trimming;
    /// shows, reads, spills, clips, retention, non-ready boundaries and open
    /// frames keep this false.
    pub trimmable: bool,
}

/// Facts gathered on demand for one Pane's window policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowFacts {
    pub boundary: WindowBoundary,
    pub write: WindowWriteState,
    pub bodies: Vec<WindowBody>,
    /// Exclusive upper bound for a trim: a cut `through` is valid only while
    /// `through < line`. It is the first line of the oldest block whose show,
    /// read/spill hold blocks trimming, or the clipped line; `None` when no
    /// block or line forbids a cut.
    pub trim_before: Option<LineNo>,
}

#[derive(Debug)]
struct BodyBuild {
    id: u64,
    bytes: u64,
    state: WindowBodyState,
    refs: Vec<WindowLineRef>,
    own_refs: usize,
    strong: usize,
    units: bool,
    shown: bool,
    clipped: bool,
    read_active: bool,
    spill_active: bool,
    outside: bool,
}

impl LineStore {
    /// Builds the Pane's window facts on demand, at the store's agreed width,
    /// without copying or unpacking contents or walking lines.
    ///
    /// Cost is expected `O(B + R)` for `B` held and pending blocks and `R`
    /// fragment intervals (one per compressed block), plus `O(B · W)` for
    /// the `W` shown view windows checked per block. The output holds one
    /// body per compressed identity and one interval per holding fragment.
    /// No content is copied or unpacked, no lines are walked, and blocks are
    /// not scanned repeatedly.
    pub(crate) fn window_facts(&self, rows: usize) -> WindowFacts {
        let pending_open = self.pending.is_some();
        let boundary = if pending_open {
            WindowBoundary::FrameOpen
        } else if self.trimmed.is_some() {
            WindowBoundary::NotReady
        } else {
            match self.protected_tail(self.width, rows) {
                Ok(tail) => WindowBoundary::Ready(tail),
                Err(_) => WindowBoundary::NotReady,
            }
        };
        let (boundary_ready, protected_first) = match boundary {
            WindowBoundary::Ready(tail) => (true, tail.first()),
            WindowBoundary::NotReady | WindowBoundary::FrameOpen => (false, None),
        };
        let accepted = if self.spill_accepted {
            self.spill.as_ref().map(|spill| spill.made())
        } else {
            None
        };
        let write = match accepted {
            Some(id) => WindowWriteState::Busy(id),
            None if pending_open || self.spill.is_some() => {
                WindowWriteState::Unavailable
            }
            None => WindowWriteState::Ready,
        };

        let mut trim_before = self.clip_trim_barrier();
        let mut index: HashMap<u64, usize> = HashMap::new();
        let mut raw: Vec<BodyBuild> = Vec::new();
        let pending = self.pending.iter().flat_map(|pending| pending.blocks.iter());
        for block in pending.chain(self.blocks.iter()) {
            let holds = self.trim_holds(block);
            if holds.blocks() {
                let at = LineNo(block.number(block.front));
                trim_before = Some(trim_before.map_or(at, |current| current.min(at)));
            }
            let Some(packed) = block.packed_body() else {
                continue;
            };
            let id = block.made;
            let bytes = u64::try_from(packed.bytes.len()).unwrap_or(u64::MAX);
            let state = if block.has_record() {
                WindowBodyState::Written
            } else if block.refused() {
                WindowBodyState::TooLarge
            } else {
                WindowBodyState::Unwritten
            };
            let slot = match index.get(&id) {
                Some(&slot) => slot,
                None => {
                    let slot = raw.len();
                    index.insert(id, slot);
                    raw.push(BodyBuild {
                        id,
                        bytes,
                        state,
                        refs: Vec::new(),
                        own_refs: 0,
                        strong: 0,
                        units: false,
                        shown: false,
                        clipped: false,
                        read_active: false,
                        spill_active: false,
                        outside: true,
                    });
                    slot
                }
            };
            let entry = &mut raw[slot];
            debug_assert_eq!(entry.bytes, bytes, "one body has one compressed size");
            debug_assert_eq!(entry.state, state, "one body has one write state");
            let first = LineNo(block.number(block.front));
            let last = LineNo(block.number(block.end - 1));
            if protected_first.is_some_and(|protected| last >= protected) {
                entry.outside = false;
            }
            entry.refs.push(WindowLineRef { first, last });
            entry.own_refs += 1;
            entry.strong = entry.strong.max(Arc::strong_count(packed));
            entry.units |= block.has_units();
            entry.shown |= holds.shown;
            entry.clipped |=
                clipped_end(self.clip, &self.blocks, block, block.end - 1).is_some();
            entry.read_active |= holds.read;
            entry.spill_active |= holds.spill;
        }

        let bodies = raw
            .into_iter()
            .map(|build| {
                let retained = build.strong > build.own_refs;
                let held = build.units
                    || build.read_active
                    || build.spill_active
                    || build.shown
                    || build.clipped;
                let executable = if pending_open {
                    false
                } else {
                    match build.state {
                        WindowBodyState::Unwritten => {
                            !build.units
                                && !(build.spill_active && accepted != Some(build.id))
                        }
                        WindowBodyState::TooLarge | WindowBodyState::Written => !held,
                    }
                };
                let trimmable = boundary_ready
                    && build.outside
                    && !retained
                    && !build.read_active
                    && !build.spill_active
                    && !build.shown
                    && !build.clipped;
                WindowBody {
                    id: build.id,
                    bytes: build.bytes,
                    state: build.state,
                    refs: build.refs,
                    retained,
                    executable,
                    trimmable,
                }
            })
            .collect();
        WindowFacts {
            boundary,
            write,
            bodies,
            trim_before,
        }
    }
}
