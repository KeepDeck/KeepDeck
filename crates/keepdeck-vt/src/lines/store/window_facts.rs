//! Per-pane facts for the history memory-window policy.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::super::block::{Block, BLOCK_LINES};
use super::super::LineNo;
use super::{clipped_end, LineStore, ProtectedTail};

/// The exact boundary status reported to the window policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowBoundary {
    /// The protected tail is exact at the store's width.
    Ready(ProtectedTail),
    /// The boundary cannot be exact yet (unsettled width, or missing exact
    /// geometry of a block it takes).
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

/// How far one resident body is on its way to the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowBodyState {
    /// A closed body not packed yet, whether it is out for that or not.
    Unpacked,
    /// A packed plain body not yet written to disk and not refused.
    Unwritten,
    /// Permanently refused preparation; it stays resident and counted.
    TooLarge,
    /// Written to disk; compressed bytes are still resident in memory.
    Written,
}

/// One held line interval referencing a resident body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowLineRef {
    pub first: LineNo,
    pub last: LineNo,
}

/// One body of closed blocks resident in memory, with all its held intervals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowBody {
    /// Stable record/block identity (`made`), shared by all its fragments.
    pub id: u64,
    /// The bytes the body takes as it is kept, packed or not yet, counted once
    /// per id.
    pub bytes: u64,
    /// Whether the body is unpacked, unwritten, permanently refused, or
    /// written.
    pub state: WindowBodyState,
    /// Intervals of every held fragment referencing this body.
    pub refs: Vec<WindowLineRef>,
    /// Whether a live reference outside the fragments' own body owners keeps
    /// the body resident; a packing it is out for is none.
    pub retained: bool,
    /// Whether the relevant action on the body can execute now.
    /// Temporary read, window, clip, pending-frame and refused-write holds
    /// clear it.
    pub executable: bool,
    /// Whether a trim may drop this body's complete line coverage and count
    /// its bytes freed now. Shows, reads, spills, clips, retention,
    /// non-ready boundaries and open frames keep this false.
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
    /// The first line of the oldest block with a record on disk: a cut reaches
    /// no record while `through < line`. `None` when no block has one.
    pub first_recorded: Option<LineNo>,
}

/// One accepted record with lines held, however many fragments they are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldRecord {
    /// The first held line of its oldest fragment.
    pub first: LineNo,
    /// The last held line of its newest fragment: once it goes, nothing holds
    /// the record.
    pub last: LineNo,
    /// The bytes its file takes.
    pub bytes: u64,
}

/// The records of the held lines, the oldest first, whether their bodies are
/// in memory or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldRecords {
    pub records: Vec<HeldRecord>,
    /// The first line of the oldest block with no record on disk, or one a
    /// spill holds: lines from it on are in memory alone. `None` when every
    /// held block has a record.
    pub first_unrecorded: Option<LineNo>,
}

/// A cheap material-change signal for one Pane's window policy.
///
/// Comparing this value avoids gathering exact window facts or recomputing
/// the protected tail on every output packet, frame close or redraw. It
/// includes the history's geometry counters, how many blocks are yet to be
/// laid out at its width, as the protected tail moves with them, block edges,
/// pending/clip/trim state, active spill/read holds and an order-independent
/// hash of the shown view windows; body packing and write results signal
/// explicitly through the owner because they do not alter these cheap fields.
#[derive(Clone, Copy, Debug, Default, Eq)]
pub struct WindowSignal {
    width: usize,
    rows: u64,
    stale: usize,
    lines: usize,
    first: Option<u64>,
    high: u64,
    made: u64,
    blocks: usize,
    oldest: Option<(u64, usize, usize, u64)>,
    newest: Option<(u64, usize, usize, u64)>,
    pending: bool,
    pending_blocks: usize,
    clip: Option<(u32, u32)>,
    trimmed: Option<(u64, usize)>,
    attempt: u64,
    spill: Option<u64>,
    spill_accepted: bool,
    read: Option<u64>,
    windows: u64,
    wipes: u64,
}

impl WindowSignal {
    /// Whether the difference from `earlier` is an ordinary coalesced change
    /// rather than an immediate width change. Ordinary changes include
    /// history growth and depth-limit shift, shown-window redraw or scroll,
    /// close/frame pending transitions and per-frame TUI updates, clip/trim
    /// state, read/spill hold changes and wipes. Geometry, wake, needed read
    /// or write results, width/depth changes and real progress reach the
    /// window through explicit owner events and are not decided by this cheap
    /// signal. A width difference stays significant as a fallback.
    pub fn ordinary_change(self, earlier: WindowSignal) -> bool {
        self != earlier && self.width == earlier.width
    }

    /// Whether nothing differs from `earlier` but the write under way: one
    /// taken since, ended, or both.
    pub fn same_but_for_writing(self, earlier: WindowSignal) -> bool {
        self == WindowSignal {
            attempt: self.attempt,
            spill: self.spill,
            spill_accepted: self.spill_accepted,
            ..earlier
        }
    }
}

impl PartialEq for WindowSignal {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.rows == other.rows
            && self.stale == other.stale
            && self.lines == other.lines
            && self.first == other.first
            && self.high == other.high
            && self.made == other.made
            && self.blocks == other.blocks
            && self.oldest == other.oldest
            && self.newest == other.newest
            && self.pending == other.pending
            && self.pending_blocks == other.pending_blocks
            && self.clip == other.clip
            && self.trimmed == other.trimmed
            && self.attempt == other.attempt
            && self.spill == other.spill
            && self.spill_accepted == other.spill_accepted
            && self.read == other.read
            && self.windows == other.windows
            && self.wipes == other.wipes
    }
}

#[derive(Debug)]
struct BodyBuild {
    id: u64,
    bytes: u64,
    state: WindowBodyState,
    refs: Vec<WindowLineRef>,
    own_refs: usize,
    strong: usize,
    shown: bool,
    clipped: bool,
    read_active: bool,
    spill_active: bool,
    outside: bool,
}

impl LineStore {
    /// Builds the cheap material-change signal for the window policy without
    /// scanning blocks, rows or lines. Cost is O(shown views).
    pub(crate) fn window_signal(&self, wipes: u64) -> WindowSignal {
        let windows = self.windows.iter().fold(0u64, |sum, window| {
            let mut mixed = window.view.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            mixed ^= window.first.rotate_left(17) ^ window.last.rotate_left(41);
            sum.wrapping_add(mixed)
        });
        WindowSignal {
            width: self.width,
            rows: self.rows,
            stale: self.stale,
            lines: self.lines,
            first: self.first(),
            high: self.high,
            made: self.made,
            blocks: self.blocks.len(),
            oldest: self
                .blocks
                .front()
                .map(|block| (block.made, block.front, block.end, block.rows)),
            newest: self
                .blocks
                .back()
                .map(|block| (block.made, block.front, block.end, block.rows)),
            pending: self.pending.is_some(),
            pending_blocks: self.pending.as_ref().map_or(0, |pending| pending.blocks.len()),
            clip: self.clip.map(|clip| (clip.k, clip.free)),
            trimmed: self.trimmed.map(|trimmed| (trimmed.made, trimmed.from)),
            attempt: self.attempt,
            spill: self.spill.as_ref().map(|spill| spill.made()),
            spill_accepted: self.spill_accepted,
            read: self.read.as_ref().map(|read| read.made()),
            windows,
            wipes,
        }
    }

    /// The records of the held lines: one walk over the blocks, nothing read
    /// or unpacked. None of them while a frame is open.
    ///
    /// O(B + F log R) for `B` held blocks, `F` of them recorded and `R`
    /// records: each recorded block is looked up once among the records
    /// found before it, in order, as a record's fragments need not stand
    /// together (one written anew between two of them).
    pub(crate) fn held_records(&self) -> HeldRecords {
        let mut held = HeldRecords {
            records: Vec::new(),
            first_unrecorded: None,
        };
        if self.pending.is_some() {
            return held;
        }
        let mut index: BTreeMap<u64, usize> = BTreeMap::new();
        for block in &self.blocks {
            let first = LineNo(block.number(block.front));
            let spill = self.trim_holds(block).spill;
            let recorded = block.recorded().filter(|_| !spill);
            let Some(recorded) = recorded else {
                held.first_unrecorded.get_or_insert(first);
                continue;
            };
            let last = LineNo(block.number(block.end - 1));
            let at = *index.entry(block.made).or_insert(held.records.len());
            match held.records.get_mut(at) {
                Some(record) => record.last = last,
                None => held.records.push(HeldRecord {
                    first,
                    last,
                    bytes: recorded.descriptor.record_len,
                }),
            }
        }
        held
    }

    /// The records a cut may take ([`WindowAction::TrimShown`]), in the order
    /// it frees them: the line the last fragment of each ends at, and the
    /// bytes its file takes. They stop at the oldest block a read or a spill
    /// holds and at the clipped line, which no such cut may reach. None while
    /// a frame is open, or when all the records together take fewer than
    /// `needed` bytes.
    ///
    /// Each is found as it is asked for: O(1) for a block passed over whose
    /// record ends in it, and otherwise O(log B + S) for the `B` held blocks
    /// and the `S` of them before the record's next fragment.
    ///
    /// [`WindowAction::TrimShown`]: super::WindowAction::TrimShown
    pub(crate) fn record_ends(&self, needed: u64) -> impl Iterator<Item = (LineNo, u64)> + '_ {
        let clip = self.clip_trim_barrier();
        let enough = self.pending.is_none() && self.recorded_bytes >= needed;
        let told = if enough { self.blocks.len() } else { 0 };
        self.blocks
            .range(..told)
            .enumerate()
            .take_while(move |(_, block)| {
                !self.trim_holds(block).busy()
                    && clip.is_none_or(|line| block.end_number() <= line.0)
            })
            .filter_map(move |(at, block)| {
                let recorded = block.recorded()?;
                let last = LineNo(block.end_number() - 1);
                self.ends_record(at)
                    .then_some((last, recorded.descriptor.record_len))
            })
    }

    /// Whether no fragment of recorded block `at`'s record is held after it.
    /// Its fragments stand in the order of its lines.
    fn ends_record(&self, at: usize) -> bool {
        let block = &self.blocks[at];
        if block.end == block.len() {
            return true;
        }
        let end = self.record_span(block.base, block.len()).end;
        let mut later = self.blocks.range(at + 1..end);
        !later.any(|later| later.made == block.made)
    }

    /// The held blocks the window's facts are told by, the oldest first, with
    /// no frame pending: each with a body in memory, the oldest recorded one,
    /// and the oldest each shown window or the read under way holds. Any
    /// other has its body on the disk alone and moves no bound of a trim. The
    /// block being written needs no search: its body is in memory.
    ///
    /// O(R + (G + W) log B) for the `R` found of the `B` held, the `G` places
    /// where those with a body do not follow one another or are a record's,
    /// each with a walk of at most [`BLOCK_LINES`] blocks, and the `W` shown
    /// windows. No block between them is passed over.
    fn telling_blocks(&self) -> Vec<&Block> {
        let mut found: Vec<usize> = Vec::with_capacity(self.resident.len() + 2);
        let mut next = 0;
        for &(base, made) in &self.resident {
            // Most follow the one before; a record's fragments may stand
            // apart, so they are always looked for.
            let follows = self
                .blocks
                .get(next)
                .is_some_and(|block| block.made == made && !block.has_record());
            if follows {
                found.push(next);
            } else {
                found.extend(self.record_blocks(made, base, BLOCK_LINES));
            }
            next = found.last().map_or(0, |at| at + 1);
        }
        // Every closed block before the oldest record has its body in memory:
        // this passes over none that was not found, but an open one.
        found.extend(self.blocks.iter().position(Block::has_record));
        for window in &self.windows {
            let at = self
                .blocks
                .partition_point(|block| block.end_number() <= window.first);
            found.extend((at < self.blocks.len()).then_some(at));
        }
        if let Some(read) = &self.read {
            let record = read.descriptor();
            let lines = usize::from(record.lines);
            found.extend(self.record_blocks(read.made(), record.base, lines).next());
        }
        found.sort_unstable();
        found.dedup();
        let found: Vec<&Block> = found.into_iter().map(|at| &self.blocks[at]).collect();
        debug_assert_eq!(
            found.iter().filter(|block| has_body(block)).count(),
            self.blocks.iter().filter(|block| has_body(block)).count(),
            "every block with a body in memory is found"
        );
        found
    }

    /// Builds the Pane's window facts on demand, at the store's agreed width,
    /// without copying or unpacking contents or walking lines.
    ///
    /// Cost, besides the protected tail's, is that of [`Self::telling_blocks`]
    /// and `O(R · W + F log D)` for the `R` blocks it finds, the `W` shown
    /// view windows checked per block and the `F` of those blocks recorded,
    /// each looked up once among the `D` records with a body found before it.
    /// While a frame is pending every held and pending block is passed over
    /// instead. Only a record's fragments share their serial — the held and
    /// the pending blocks alike, as the store's check holds — so a block
    /// without a record opens its own body with no lookup, nor is a record
    /// whose body left memory looked up. The output holds one
    /// body per identity, packed or closed and not packed yet, and one
    /// interval per holding fragment. No content is copied or unpacked, no
    /// lines are walked, and blocks are not scanned repeatedly.
    ///
    /// The head's trimmed rows that wait for a read leave the boundary exact:
    /// it takes the rows of the blocks it protects alone, and names the head's
    /// need itself when the head is one of them.
    pub(crate) fn window_facts(&self, rows: usize) -> WindowFacts {
        let pending_open = self.pending.is_some();
        let boundary = if pending_open {
            WindowBoundary::FrameOpen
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
        let mut first_recorded: Option<LineNo> = None;
        let mut index: BTreeMap<u64, usize> = BTreeMap::new();
        let mut raw: Vec<BodyBuild> = Vec::new();
        let blocks: Vec<&Block> = match &self.pending {
            Some(pending) => pending.blocks.iter().chain(&self.blocks).collect(),
            None => self.telling_blocks(),
        };
        for block in blocks {
            let first = LineNo(block.number(block.front));
            let holds = self.trim_holds(block);
            if holds.blocks() {
                trim_before = Some(trim_before.map_or(first, |current| current.min(first)));
            }
            let recorded = block.has_record();
            if recorded {
                first_recorded = first_recorded.or(Some(first));
            }
            let (bytes, state, strong) = if let Some(packed) = block.packed_body() {
                let state = if recorded {
                    WindowBodyState::Written
                } else if block.refused() {
                    WindowBodyState::TooLarge
                } else {
                    WindowBodyState::Unwritten
                };
                (packed.bytes.len(), state, Arc::strong_count(packed))
            } else if let Some(body) = block.closed_body() {
                // The packing it is out for lets go of it by itself.
                let strong = Arc::strong_count(body) - usize::from(block.out);
                (body.len(), WindowBodyState::Unpacked, strong)
            } else {
                continue;
            };
            let id = block.made;
            let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
            let slot = if recorded {
                *index.entry(id).or_insert(raw.len())
            } else {
                raw.len()
            };
            if slot == raw.len() {
                raw.push(BodyBuild {
                    id,
                    bytes,
                    state,
                    refs: Vec::new(),
                    own_refs: 0,
                    strong: 0,
                    shown: false,
                    clipped: false,
                    read_active: false,
                    spill_active: false,
                    outside: true,
                });
            }
            let entry = &mut raw[slot];
            debug_assert_eq!(entry.bytes, bytes, "one body has one size");
            debug_assert_eq!(entry.state, state, "one body has one state");
            let last = LineNo(block.number(block.end - 1));
            if protected_first.is_some_and(|protected| last >= protected) {
                entry.outside = false;
            }
            entry.refs.push(WindowLineRef { first, last });
            entry.own_refs += 1;
            entry.strong = entry.strong.max(strong);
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
                let held = build.read_active
                    || build.spill_active
                    || build.shown
                    || build.clipped;
                let executable = if pending_open {
                    false
                } else {
                    match build.state {
                        // Nothing to write or release until it is packed.
                        WindowBodyState::Unpacked => false,
                        WindowBodyState::Unwritten => {
                            !(build.spill_active && accepted != Some(build.id))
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
            first_recorded,
        }
    }
}

/// Whether closed `block`'s body is in memory, packed or not.
fn has_body(block: &Block) -> bool {
    block.packed_body().is_some() || block.closed_body().is_some()
}
