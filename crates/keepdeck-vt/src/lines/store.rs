//! The history: lines that left the main screen, in blocks, numbered for
//! good, counted against the history limit by the rows they arrived in, and
//! laid out when read — at the store's width, or at any other a view reads
//! them at. Their rows at the width their block is laid out at, which it
//! keeps, are kept by line; at one other width by block, counted when read
//! and kept while the block holds the same lines. Its closed blocks outside
//! the views' windows — one window a view, each kept until the frame closes
//! — are handed out to be packed, and read through a cache once packed.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::{ControlFlow, Range};

use super::block::count_line;
use super::block::{Block, Input, Prefix, Weight};
use super::line::{given_len, layout, LinePrefix, LineText, Shape};
use super::pack::{Cache, PackJob, PackOutcome, Packed};
use super::reconcile::{reconcile_streaming, Fate, PendingHashes};
use super::{LineNo, Need, Scratch, Toward};
use crate::record;
use crate::{Row, RowId};

mod arrived;
mod body;
mod estimate;
mod height;
mod partial;
mod read;
mod release;
mod snapshot;
mod spill;
mod sums;
mod width;
mod window;
mod window_facts;
pub(crate) use arrived::Uneven;
pub(crate) use height::{CountedLines, HeightStep, HeightWalk, IndexedRow};
pub use spill::{
    Finished, ReadAvailability, ReadFinish, ReadJob, ReadKind, ReadOutcome, Receipt, Refusal,
    Reserve, SpillJob, SpillOutcome,
};
pub use window::{ProtectedTail, WindowAction, WindowOutcome};
pub use window_facts::{
    HeldRecord, HeldRecords, WindowBody, WindowBodyState, WindowBoundary, WindowFacts,
    WindowLineRef, WindowSignal, WindowWriteState,
};
use spill::{Read, Spill};
use sums::Kept;

/// The row from which to move at the view's width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekFrom {
    First,
    Last,
    Row(RowId),
}

/// A relative move at one width. On a miss only the current row and
/// remaining distance change. No block or queue index survives the read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seek {
    pub(crate) from: SeekFrom,
    width: usize,
    pub(crate) by: i64,
    pub(crate) remaining: u64,
}

impl Seek {
    pub(crate) fn new(from: SeekFrom, width: usize, by: i64) -> Self {
        Self {
            from,
            width: width.max(1),
            by,
            remaining: by.unsigned_abs(),
        }
    }

    /// Change the total distance without retracing the rows already crossed.
    /// The cursor and width still belong to the same walk.
    pub fn retarget(mut self, by: i64) -> Option<Self> {
        if by.is_negative() != self.by.is_negative() {
            return None;
        }
        let crossed = self.by.unsigned_abs() - self.remaining;
        self.remaining = by.unsigned_abs().checked_sub(crossed)?;
        self.by = by;
        Some(self)
    }

    /// The signed distance already covered, including earlier attempts.
    /// Even i64::MIN can be completely unspent at the oldest row.
    pub(crate) fn moved(self, unused: u64) -> i64 {
        (i128::from(self.by) - i128::from(self.by.signum()) * i128::from(unused)) as i64
    }
}

/// The outcome of moving through the held rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekResult {
    /// The actual destination, distance and edges, even for a zero move.
    Reached {
        position: RowId,
        moved: i64,
        first: bool,
        last: bool,
    },
    /// Load this record and continue with `RenderView::resume_step`.
    Need { need: Need, resume: Seek },
    /// The requested row or the continuation line is no longer held.
    Lost,
    /// There is no first or last row.
    Empty,
}

enum Line<'a> {
    Rows(&'a [Row], Option<u32>),
    Again(&'a [Row], Weight),
    Stored {
        source: &'a Block,
        index: usize,
        end: u32,
    },
    Encoded(&'a Prefix),
}

struct PendingLines<'a> {
    blocks: &'a VecDeque<Block>,
    lines: usize,
}

impl PendingHashes for PendingLines<'_> {
    fn len(&self) -> usize {
        self.lines
    }

    fn each(&self, visit: &mut dyn FnMut(usize, u64)) {
        let mut at = 0;
        for block in self.blocks {
            for index in block.front..block.end {
                visit(at, block.hash(index));
                at += 1;
            }
        }
    }
}

pub(crate) struct LineStore {
    /// The held lines' blocks, oldest first; only the last may be open.
    blocks: VecDeque<Block>,
    /// How many rows the history may hold, counted at each line's arrival.
    limit: usize,
    /// The width lines are laid out at when read.
    width: usize,
    /// The held blocks' rows, each at the width it is laid out at: the held
    /// lines' rows at `width` while none is `stale`.
    rows: u64,
    /// How many held blocks are laid out at another width than `width`.
    stale: usize,
    /// How many more rows the scrollbar takes those blocks for at `width`
    /// than they have at their own, the head left out (`stale_shift_at`):
    /// its rows change as its lines leave, and it is asked anew.
    stale_shift: i64,
    /// The heights of the blocks between the oldest and the newest summed up
    /// for a scrollbar at the widths asked for last (`height_changed`).
    sums: RefCell<Kept>,
    /// The held lines' rows at the widths they arrived at.
    arrival: u64,
    lines: usize,
    /// One past the highest number the store has held.
    high: u64,
    /// The limit dropped a line since it last rose: the history is full and
    /// older lines existed.
    cut: bool,
    /// The lines ED3 or RIS set aside until the frame closes.
    pending: Option<Pending>,
    /// The deferred prefix boundary of the newest held line while its tail
    /// is on the screen and its original shape, arrival, bytes and serial
    /// stand: reading and the limit see its prefix, a resize moves the
    /// boundary, and any other change seals it first.
    clip: Option<Clip>,
    /// The head Simple record's rows trimmed while laid out narrower than its
    /// `max_cells`, deferred until its forms are loaded.
    trimmed: Option<Trimmed>,
    /// Resolving the trimmed head, or laying a record just read out at the
    /// store's width, changed the store's rows since the owner last took the
    /// notification.
    trim_shifted: bool,
    /// The next block's serial.
    made: u64,
    /// The windows the views shown since the frame's last close show, one
    /// a view: their blocks are not packed.
    windows: Vec<Window>,
    /// The packed blocks' bodies read last, unpacked.
    cache: Cache,
    /// The one spill job in flight, if any.
    spill: Option<Spill>,
    /// Whether `spill` holds one actually accepted write attempt whose job
    /// was issued, rather than an attempt waiting for its refusal.
    spill_accepted: bool,
    /// The one read job in flight, if any.
    read: Option<Read>,
    /// Accepted records whose last held fragment has left, once each.
    released_records: Vec<Reserve>,
    /// Monotonic spill attempt counter.
    attempt: u64,
    /// The closed blocks not packed yet, held or set aside, by `Block::key`,
    /// the oldest first: where a limited packing scan looks, so it passes over
    /// no packed or recorded block. One out to be packed or shown stays here,
    /// and whether one may go is asked of the block itself; one too large to
    /// be packed leaves for good.
    unpacked: BTreeSet<(u64, u64)>,
    /// The closed blocks whose body is in memory, packed or not, held or set
    /// aside, by `Block::key`, the oldest first; the fragments of a record
    /// under the one key they share. From its close a block is here until it
    /// leaves, or its record's body is let go of: where the window's facts
    /// look, so they pass over no block whose body is on the disk alone.
    resident: BTreeSet<(u64, u64)>,
    /// The accepted records with a fragment held or set aside, each with its
    /// base: where a record named by its reserve alone is looked for. From
    /// its acceptance a record is here until its last fragment leaves; whose
    /// a block is, the block itself tells.
    recorded: BTreeMap<Reserve, u64>,
    /// The bytes the files of those records take together.
    recorded_bytes: u64,
    /// The candidate a limited scan is waiting for room to reserve, by
    /// `Block::key`.
    pack_wait: Option<(u64, u64)>,
}

/// A head Simple record trimmed while laid out narrower than its
/// `max_cells`: its block's rows still include the phantom rows
/// `from..front`, resolved when the record's forms are loaded or a new width
/// is committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Trimmed {
    made: u64,
    from: usize,
}

fn count_shapes(shapes: &[Shape], indices: Range<usize>, width: usize) -> u64 {
    indices
        .map(|index| {
            let shape = shapes[index];
            u64::from(count_line(shape, shape.cells(), None, index, width))
        })
        .sum()
}

/// Where the newest held line is divided between the history and the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clip {
    /// The physical cell boundary `k` of the newest held line.
    k: u32,
    /// The empty cells immediately before `k` at the end of its last row,
    /// capped by the width its block is laid out at, where it was cut.
    free: u32,
    /// The rows the line arrived in that its part before `k` does not take:
    /// the limit counts them with the tail on the screen, if at all.
    owed: u32,
}

/// The history ED3 or RIS set aside: matched to the reprint when the frame
/// closes.
struct Pending {
    blocks: VecDeque<Block>,
    /// Every pending number is below it: the ring's first line's number
    /// when the history was set aside.
    end: u64,
    cut: bool,
    /// The first block's rows trimmed then and not subtracted yet.
    trimmed: Option<Trimmed>,
}

/// A line taken back off the store's tail.
pub(crate) struct Pulled {
    pub(crate) number: u64,
    /// Where its rows start in the store: a split tail's in the line before.
    pub(crate) start: (LineNo, u32),
    /// Its rows at the store's width.
    pub(crate) rows: Vec<Row>,
    /// Its arrival rows when it is a whole line; a split tail has none.
    pub(crate) arrival: Option<u32>,
    /// Its hash, for a whole line too.
    pub(crate) hash: Option<u64>,
    /// Its rows end at the boundary its tail was taken at: the ring's first
    /// line goes on with them, and the arrival and the hash are of both.
    pub(crate) head: bool,
}

impl Pulled {
    /// What it counted against the limit, for a whole line.
    pub(crate) fn weight(&self) -> Option<Weight> {
        Some(Weight {
            rows: self.arrival?,
            hash: self.hash?,
        })
    }

    /// How many cells its rows give the line that goes on with row `next`,
    /// all laid out at `width`.
    pub(crate) fn cells(&self, next: &Row, width: usize) -> u32 {
        let below = self.rows.iter().skip(1).chain([next]);
        let given = |(row, below)| given_len(row, below, width) as u32;
        self.rows.iter().zip(below).map(given).sum()
    }
}

/// How much of the newest held line's tail came back to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Returned {
    /// Its first rows: the rest is on the screen still.
    Part,
    /// All of it: line `number` is whole again.
    Whole { number: u64 },
}

/// What closing a frame did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Closed {
    /// No lines were pending.
    Nothing,
    /// The reprint matched: the pending lines are the history again, and the
    /// ring's first line is numbered `next`; `changed` took new content.
    Matched { next: u64, changed: Vec<LineNo> },
    /// Nothing matched: the pending lines are gone, and the lines stored
    /// since keep their numbers.
    Unmatched,
}

/// Why a scan stopped before the end of the held lines. It borrows nothing:
/// it can be kept while a record is loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanStop {
    /// The visitor returned `Break`.
    Visitor,
    /// The next line belongs to a record whose whole body must be loaded. It
    /// was not visited, and every held line before it was: a scan `from` it
    /// `toward` the same way goes on with it, repeating none.
    Need {
        need: Need,
        from: LineNo,
        toward: Toward,
    },
}

impl LineStore {
    pub(crate) fn new(limit: usize, width: usize) -> Self {
        Self {
            blocks: VecDeque::new(),
            limit,
            width,
            rows: 0,
            stale: 0,
            stale_shift: 0,
            sums: RefCell::default(),
            arrival: 0,
            lines: 0,
            high: 0,
            cut: false,
            pending: None,
            clip: None,
            trimmed: None,
            trim_shifted: false,
            made: 0,
            windows: Vec::new(),
            cache: Cache::default(),
            spill: None,
            spill_accepted: false,
            read: None,
            released_records: Vec::new(),
            attempt: 0,
            unpacked: BTreeSet::new(),
            resident: BTreeSet::new(),
            recorded: BTreeMap::new(),
            recorded_bytes: 0,
            pack_wait: None,
        }
    }

    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    pub(crate) fn width(&self) -> usize {
        self.width
    }

    /// A new limit: a lower one is applied by the caller's `fit`; a higher
    /// one keeps everything, and the history is no longer full.
    pub(crate) fn set_limit(&mut self, limit: usize) {
        if limit > self.limit {
            self.cut = false;
        }
        self.limit = limit;
    }

    /// The held lines' rows at the widths they arrived at, which the limit
    /// counts: of a line divided at a boundary, those before it.
    pub(crate) fn arrival(&self) -> u64 {
        self.arrival - self.clip.map_or(0, |clip| u64::from(clip.owed))
    }

    pub(crate) fn lines(&self) -> usize {
        self.lines
    }

    /// The first held line's number.
    pub(crate) fn first(&self) -> Option<u64> {
        self.blocks.front().map(|block| block.number(block.front))
    }

    /// One past the highest number the store has held: a number no line had.
    pub(crate) fn high(&self) -> u64 {
        self.high
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Stores the logical line `rows` as line `number`, above every held one;
    /// it counts `arrival` rows against the limit (by default, its rows).
    pub(crate) fn push(&mut self, rows: &[Row], number: u64, arrival: Option<u32>) {
        if !self.resolve_clip() {
            return;
        }
        self.push_line(Line::Rows(rows, arrival), number);
    }

    /// The same for a line taken back off the store with `weight`: it counts
    /// that again if it is the same line still, and its rows if not. Returns
    /// what it counts, none when it is not stored.
    pub(crate) fn push_again(&mut self, rows: &[Row], number: u64, weight: Weight) -> Option<u32> {
        if !self.resolve_clip() {
            return None;
        }
        self.push_line(Line::Again(rows, weight), number)
    }

    /// Encodes `line` as line `number`: what it counts against the limit;
    /// none, with nothing changed, when its body is not in memory.
    fn push_line(&mut self, line: Line<'_>, number: u64) -> Option<u32> {
        let Self {
            blocks,
            cache,
            width,
            made,
            high,
            rows,
            arrival,
            lines,
            unpacked,
            resident,
            ..
        } = self;
        let (line, read) = match line {
            Line::Stored { source, index, end } => {
                match body::take_block(cache, source) {
                    Ok(read) => (Line::Stored { source, index, end }, Some(read)),
                    Err(_) => return None,
                }
            }
            line => (line, None),
        };
        let width = *width;
        *high = (*high).max(number + 1);
        if !blocks.back().is_some_and(|block| block.takes(number, width)) {
            close_newest(blocks, unpacked, resident);
            blocks.push_back(Block::new(number, *made, width));
            *made += 1;
        }
        let block = blocks.back_mut().expect("a block takes the line");
        let (line_rows, line_arrival) = match line {
            Line::Rows(rows, arrival) => block.push_line(Input::Rows(rows, arrival)),
            Line::Again(rows, weight) => block.push_line(Input::Again(rows, weight)),
            Line::Stored { source, index, end } => {
                let read = read.as_ref().expect("a stored line read its body");
                let view = read.bytes.view();
                let (line, shape) = body::line(source, &view, read.shapes, index);
                let palette = view.palette();
                let prefix = LinePrefix::new(shape, end);
                let arrival =
                    partial::capped_arrival(shape, line.layout, end, source.arrival(index));
                block.push_line(Input::Stored {
                    line,
                    prefix,
                    palette,
                    arrival,
                })
            }
            Line::Encoded(prefix) => block.push_line(Input::Encoded(prefix)),
        };
        if block.closed_body().is_some() {
            unpacked.insert(block.key());
            resident.insert(block.key());
        }
        *rows += line_rows;
        *arrival += u64::from(line_arrival);
        *lines += 1;
        Some(line_arrival)
    }

    /// Drops `block`, forgetting its cached body when no owner of its record remains.
    /// A recorded block that was the last holder of its record reports its reserve once.
    fn discard(&mut self, block: Block) {
        self.unpacked.remove(&block.key());
        if block.releases_record() {
            self.resident.remove(&block.key());
            if let Some(recorded) = block.recorded() {
                if self.recorded.remove(&recorded.reserve).is_some() {
                    self.recorded_bytes -= recorded.descriptor.record_len;
                }
                self.released_records.push(recorded.reserve);
            }
            self.cache.forget(block.made);
        }
    }

    /// Takes the reserves of recorded blocks whose last fragment has left
    /// since the last call, once per record.
    pub(crate) fn take_released_records(&mut self) -> Vec<Reserve> {
        std::mem::take(&mut self.released_records)
    }

    /// Evicts the oldest lines while the history and `open` more rows are
    /// over the limit. Returns how many of the `open` rows must go too when
    /// no stored line is left.
    pub(crate) fn fit(&mut self, open: usize) -> usize {
        let limit = self.limit as u64;
        while self.arrival() + open as u64 > limit && self.lines > 0 {
            self.evict();
        }
        let over = (self.arrival() + open as u64).saturating_sub(limit) as usize;
        if over > 0 {
            self.cut = true;
        }
        over
    }

    /// Line `number`, longer than the limit, goes by: as if stored and
    /// evicted at once, with every held line before it.
    pub(crate) fn pass(&mut self, number: u64) {
        self.evict_all();
        self.high = self.high.max(number + 1);
        self.cut = true;
    }

    /// The emptied oldest block leaves the held ones.
    fn pop_oldest(&mut self) -> Block {
        // The next one is the head from now on.
        self.stale_shift -= self.stale_shift_at(1);
        let block = self.blocks.pop_front().expect("the emptied block");
        self.sums.get_mut().oldest_left();
        if block.laid != self.width {
            self.stale -= 1;
        }
        block
    }

    /// Whether line `number` is held.
    pub(crate) fn holds(&self, number: u64) -> bool {
        self.holding(number).is_some()
    }

    /// Fragments are ordered by line number, with possible gaps between them.
    fn holding(&self, number: u64) -> Option<usize> {
        let at = self.blocks.partition_point(|block| block.end_number() <= number);
        let block = self.blocks.get(at)?;
        (number >= block.number(block.front)).then_some(at)
    }

    /// The held blocks within the numbers of the record whose lines are
    /// numbered from `base` over `lines` — its whole length, held or not —
    /// by index: every fragment of it, one whose start left included, as a
    /// fragment keeps the record's base, and whatever stands between them,
    /// a reprint's lines or another record's. Found by number rather than by
    /// a pass over every block: the blocks ending at or before `base` and
    /// those starting at or past its end are skipped by halving, as numbers
    /// rise. O(log B); a walk over it O(S), S the blocks it holds.
    pub(super) fn record_span(&self, base: u64, lines: usize) -> Range<usize> {
        span_in(&self.blocks, base, lines)
    }

    /// The held blocks of the record `made` within [`Self::record_span`], by
    /// index, oldest first; the one block of an unrecorded `made`. Checked
    /// against the passes by `made` alone, for where those passes look a
    /// record or an unrecorded block up.
    pub(super) fn record_blocks(
        &self,
        made: u64,
        base: u64,
        lines: usize,
    ) -> impl Iterator<Item = usize> + '_ {
        let span = self.record_span(base, lines);
        self.blocks
            .range(span.clone())
            .zip(span)
            .filter(move |(block, _)| block.made == made)
            .map(|(_, at)| at)
    }

    /// The oldest held line leaves, in O(1): its block with its last line.
    /// A Simple head laid out narrower than its `max_cells` subtracts its
    /// exact rows when its forms are cached, and otherwise keeps the removed
    /// rows deferred at the head until its forms are loaded.
    fn evict(&mut self) {
        let narrow_simple = self
            .blocks
            .front()
            .and_then(|block| Some(block.laid < block.simple_max_cells()? as usize))
            .unwrap_or(false);
        if narrow_simple {
            let (made, laid, index, arrival) = {
                let block = self.blocks.front().expect("a held line");
                let index = block.front;
                (block.made, block.laid, index, block.arrival(index))
            };
            let deferred_from = self
                .trimmed
                .filter(|trimmed| trimmed.made == made)
                .map(|trimmed| trimmed.from);
            let removed = self.cache.shapes(made).map(|shapes| {
                count_shapes(shapes, deferred_from.unwrap_or(index)..index + 1, laid)
            });
            let emptied = {
                let block = self.blocks.front_mut().expect("a held line");
                block.front += 1;
                if let Some(removed) = removed {
                    block.rows -= removed;
                }
                block.front == block.end
            };
            if let Some(removed) = removed {
                self.rows -= removed;
                self.trim_shifted = true;
                if deferred_from.is_some() {
                    self.trimmed = None;
                }
            } else if self.trimmed.is_none() {
                self.trimmed = Some(Trimmed { made, from: index });
            }
            self.arrival -= u64::from(arrival);
            self.lines -= 1;
            self.cut = true;
            if emptied {
                let block = self.pop_oldest();
                self.rows -= block.rows;
                if self
                    .trimmed
                    .as_ref()
                    .is_some_and(|trimmed| trimmed.made == made)
                {
                    self.trimmed = None;
                    self.trim_shifted = true;
                }
                self.discard(block);
                if self.blocks.is_empty() {
                    self.clip = None;
                }
            }
            return;
        }
        let block = self.blocks.front_mut().expect("a held line");
        let (rows, arrival) = block.drop_front();
        self.rows -= rows;
        self.arrival -= u64::from(arrival);
        self.lines -= 1;
        self.cut = true;
        let emptied = block.front == block.end;
        if emptied {
            let block = self.pop_oldest();
            if self
                .trimmed
                .as_ref()
                .is_some_and(|trimmed| trimmed.made == block.made)
            {
                self.trimmed = None;
            }
            self.discard(block);
            if self.blocks.is_empty() {
                self.clip = None;
            }
        }
    }

    /// Every held line leaves, as the limit drops them.
    pub(crate) fn evict_all(&mut self) {
        if self.lines > 0 {
            self.cut = true;
        }
        while let Some(block) = self.blocks.pop_front() {
            self.discard(block);
        }
        (self.rows, self.stale, self.arrival, self.lines) = (0, 0, 0, 0);
        self.stale_shift = 0;
        self.sums.get_mut().clear();
        self.clip = None;
        self.trimmed = None;
    }

    /// Takes the newest held line back, laid out at the store's width, its
    /// block with it; none when its body is not in memory, and it stays.
    pub(crate) fn pull(&mut self) -> Option<Pulled> {
        let newest = self.blocks.back()?;
        if !body::available(&self.cache, newest) {
            return None;
        }
        if !self.resolve_clip() || !self.lay_last() {
            return None;
        }
        self.take_last()
    }

    /// Takes the rest of the newest held line back, whose tail is the start
    /// of the ring's first line still: its rows up to the boundary, with what
    /// the whole line arrived in and its hash. None, with nothing changed,
    /// when no boundary stands or its body is not in memory.
    pub(crate) fn pull_head(&mut self) -> Option<Pulled> {
        self.clip?;
        if self.blocks.back()?.laid != self.width {
            return None;
        }
        self.take_last()
    }

    /// Takes the newest held line, laid out at the store's width, up to its
    /// boundary when one stands.
    fn take_last(&mut self) -> Option<Pulled> {
        let width = self.width;
        let end = self.clip.map(|clip| clip.k);
        let block = self.blocks.back_mut()?;
        let index = block.end.checked_sub(1)?;
        let rows = match line_rows_until(&mut self.cache, block, index, end, width) {
            Ok(rows) => rows,
            Err(_) => return None,
        };
        let row_count = u32::try_from(rows.len()).ok()?;
        let number = block.number(index);
        let hash = block.hash(index);
        self.clip = None;
        let block = self.blocks.back_mut()?;
        let (removed_rows, arrival) = block.drop_back_with_rows(row_count);
        let emptied = block.front == block.end;
        if emptied {
            let block = self.blocks.pop_back().expect("the emptied block");
            self.height_changed(self.blocks.len().saturating_sub(1));
            if self.blocks.is_empty()
                && self
                    .trimmed
                    .as_ref()
                    .is_some_and(|trimmed| trimmed.made == block.made)
            {
                self.rows -= block.rows;
                self.trimmed = None;
            }
            self.discard(block);
        }
        self.rows -= removed_rows;
        self.arrival -= u64::from(arrival);
        self.lines -= 1;
        Some(Pulled {
            number,
            start: (LineNo(number), 0),
            rows,
            arrival: Some(arrival),
            hash: Some(hash),
            head: end.is_some(),
        })
    }

    /// Visits the held lines from `from` (or the next held one that way)
    /// toward `toward`, until `visit` breaks or a body must be loaded.
    pub(crate) fn scan(
        &mut self,
        from: u64,
        toward: Toward,
        visit: &mut dyn FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> ControlFlow<ScanStop> {
        self.scan_with_tail(from, toward, None, visit)
    }

    pub(crate) fn scan_with_tail(
        &mut self,
        from: u64,
        toward: Toward,
        tail: Option<(&[Row], &mut Scratch)>,
        visit: &mut dyn FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> ControlFlow<ScanStop> {
        let Self {
            blocks,
            cache,
            clip,
            ..
        } = self;
        let clip = *clip;
        let (tail_rows, mut scratch) = match tail {
            Some((rows, scratch)) => (Some(rows), Some(scratch)),
            None => (None, None),
        };
        let mut each = |blocks: &VecDeque<Block>,
                        block: &Block,
                        indices: &mut dyn Iterator<Item = usize>|
         -> ControlFlow<ScanStop> {
            let mut indices = indices.peekable();
            let Some(&first) = indices.peek() else {
                return ControlFlow::Continue(());
            };
            let read = match body::take_block(cache, block) {
                Ok(read) => read,
                Err(need) => {
                    return ControlFlow::Break(ScanStop::Need {
                        need,
                        from: LineNo(block.number(first)),
                        toward,
                    });
                }
            };
            let view = read.bytes.view();
            for index in indices {
                let (line, shape) = body::line(block, &view, read.shapes, index);
                let clipped = clipped_end(clip, blocks, block, index);
                let end = clipped.unwrap_or(shape.cells());
                let number = LineNo(block.number(index));
                if let (Some(k), Some(rows), Some(scratch)) =
                    (clipped, tail_rows, scratch.as_deref_mut())
                {
                    let (_, text) = scratch.read_parts(
                        Some((line, LinePrefix::new(shape, k), view.palette())),
                        rows,
                        block.arrival(index),
                    );
                    if visit(number, &text).is_break() {
                        return ControlFlow::Break(ScanStop::Visitor);
                    }
                } else {
                    let text = LineText::new(line, LinePrefix::new(shape, end));
                    if visit(number, &text).is_break() {
                        return ControlFlow::Break(ScanStop::Visitor);
                    }
                }
            }
            ControlFlow::Continue(())
        };
        match toward {
            Toward::Newer => {
                let first = blocks.partition_point(|block| block.end_number() <= from);
                for block in blocks.range(first..) {
                    let start = from.saturating_sub(block.base).max(block.front as u64);
                    if let ControlFlow::Break(stop) =
                        each(blocks, block, &mut (start as usize..block.end))
                    {
                        return ControlFlow::Break(stop);
                    }
                }
            }
            Toward::Older => {
                let past = blocks.partition_point(|block| block.number(block.front) <= from);
                for block in blocks.range(..past).rev() {
                    let end = from
                        .saturating_add(1)
                        .saturating_sub(block.base)
                        .min(block.end as u64);
                    if let ControlFlow::Break(stop) =
                        each(blocks, block, &mut (block.front..end as usize).rev())
                    {
                        return ControlFlow::Break(stop);
                    }
                }
            }
        }
        ControlFlow::Continue(())
    }

    // --- Packing --------------------------------------------------------------

    /// View `view` shows nothing any more: its window goes, and the blocks
    /// only it showed are handed out to be packed again.
    pub(crate) fn forget_view(&mut self, view: u64) {
        self.windows.retain(|window| window.view != view);
    }

    /// The frame closed: no window stands until a view is drawn again, so a
    /// view no longer drawn keeps nothing unpacked.
    pub(crate) fn forget_windows(&mut self) {
        self.windows.clear();
    }

    /// The newest closed block that is not packed, not out to be packed and
    /// not shown, handed out to be packed. It is out until its result is
    /// installed: one that never is leaves the block unpacked for good.
    /// Nothing is handed out while lines are pending: the frame's close
    /// drops the set-aside blocks or the reprint's, so packing waits for it.
    pub(crate) fn take_pack_job(&mut self) -> Option<PackJob> {
        if self.pending.is_some() {
            return None;
        }
        let Self {
            blocks, windows, ..
        } = self;
        let windows = &*windows;
        blocks
            .iter_mut()
            .rev()
            .find_map(|block| block.pack_job(|block| shown(block, windows)))
    }

    /// One non-blocking attempt to take a closed block for packing, asking
    /// `admit` to reserve its worst-case bytes before the block goes out.
    ///
    /// A [`NoJob`](PackOutcome::NoJob) means no eligible candidate remains.
    /// A [`Waiting`](PackOutcome::Waiting) leaves the chosen candidate not
    /// out for the next attempt, which offers it again before any other
    /// block. An [`Issued`](PackOutcome::Issued) ties the taken job to the
    /// caller's token. Blocks over `MAX_RAW_LEN` or whose reservation does
    /// not fit are skipped for good by later limited scans while their body
    /// stays unchanged; the unlimited `take_pack_job` keeps its contract.
    pub(crate) fn take_pack_job_with<R>(
        &mut self,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> PackOutcome<R> {
        if self.pending.is_some() {
            return PackOutcome::NoJob;
        }
        let mut waited = self.pack_wait.take();
        loop {
            let candidate = waited
                .take()
                .into_iter()
                .chain(self.unpacked.iter().rev().copied())
                .find_map(|key| self.packable(key));
            let Some((at, raw_len)) = candidate else {
                return PackOutcome::NoJob;
            };
            let key = self.blocks[at].key();
            let Ok(estimate) = record::pack_reservation(raw_len) else {
                self.unpacked.remove(&key);
                continue;
            };
            let Some(token) = admit(estimate) else {
                self.pack_wait = Some(key);
                return PackOutcome::Waiting;
            };
            let windows = &self.windows;
            return match self.blocks[at].pack_job(|block| shown(block, windows)) {
                Some(job) => PackOutcome::Issued { job, token },
                None => PackOutcome::NoJob,
            };
        }
    }

    /// The held block `key` names, by index, and its raw length, when packing
    /// could take it now.
    fn packable(&self, key: (u64, u64)) -> Option<(usize, usize)> {
        let at = closed_at(&self.blocks, key)?;
        let raw_len = self.blocks[at].pack_body_len(|block| shown(block, &self.windows))?;
        Some((at, raw_len))
    }

    /// A packing comes back: the block it was made from keeps the packed
    /// body, if the store still has it — held or set aside — unpacked and
    /// not shown. A block a window shows now is handed out again once none
    /// does; a result for a block that is gone is dropped. The last line of
    /// the block that took it, if one did.
    pub(crate) fn install(&mut self, packed: Packed) -> Option<LineNo> {
        let Self {
            blocks,
            pending,
            windows,
            unpacked,
            ..
        } = self;
        let block = match closed_at(blocks, packed.key) {
            Some(at) => &mut blocks[at],
            None => {
                let blocks = &mut pending.as_mut()?.blocks;
                let at = closed_at(blocks, packed.key)?;
                &mut blocks[at]
            }
        };
        let visible = shown(block, windows);
        if !block.install(packed, visible) {
            return None;
        }
        unpacked.remove(&block.key());
        Some(LineNo(block.number(block.end - 1)))
    }

    // --- ED3, RIS and the frame's close ----------------------------------

    /// ED3 and RIS: the held lines are set aside as pending, every number
    /// below `end`; the store goes on empty. Nothing happens when it holds
    /// no line. Lines must not be pending already.
    pub(crate) fn set_aside(&mut self, end: u64) {
        debug_assert!(self.pending.is_none(), "one cycle at a time");
        if !self.resolve_clip() {
            return;
        }
        if self.lines == 0 {
            return;
        }
        self.pending = Some(Pending {
            blocks: std::mem::take(&mut self.blocks),
            end,
            cut: self.cut,
            trimmed: self.trimmed.take(),
        });
        (self.rows, self.stale, self.arrival, self.lines, self.cut) = (0, 0, 0, 0, false);
        self.stale_shift = 0;
        self.sums.get_mut().clear();
    }

    /// The frame closed: the lines stored since the history was set aside
    /// are matched to the pending ones (`reconcile`) and the result is the
    /// history. The caller applies the limit after.
    pub(crate) fn close_frame(&mut self, screen_rows: usize) -> Closed {
        let Some(pending) = self.pending.take() else {
            return Closed::Nothing;
        };
        let mut incoming = Vec::new();
        for block in &self.blocks {
            for index in block.front..block.end {
                incoming.push(block.hash(index));
            }
        }
        // No reprint: the pending lines are dropped without touching their
        // depth, so the peak does not grow with the history.
        if incoming.is_empty() {
            for block in pending.blocks {
                self.discard(block);
            }
            return Closed::Unmatched;
        }
        let lines: usize = pending
            .blocks
            .iter()
            .map(|block| block.end - block.front)
            .sum();
        let source = PendingLines {
            blocks: &pending.blocks,
            lines,
        };
        let fates = reconcile_streaming(&source, &incoming, pending.cut, screen_rows);
        if !fates
            .iter()
            .any(|fate| matches!(fate, Fate::Same(_) | Fate::Changed(_)))
        {
            for block in pending.blocks {
                self.discard(block);
            }
            return Closed::Unmatched;
        }
        let cut = pending.cut || self.cut || fates.contains(&Fate::Skipped);
        let cycle = std::mem::take(&mut self.blocks);
        let mut new_starts = Vec::with_capacity(cycle.len());
        let mut flat = 0;
        for (at, block) in cycle.iter().enumerate() {
            new_starts.push((flat, at));
            flat += block.end - block.front;
        }
        let locate = |index: usize| -> (usize, usize) {
            let at = new_starts
                .partition_point(|(start, _)| *start <= index)
                .saturating_sub(1);
            let (start, block) = new_starts[at];
            (block, cycle[block].front + (index - start))
        };
        (self.rows, self.stale, self.arrival, self.lines) = (0, 0, 0, 0);
        self.stale_shift = 0;
        self.sums.get_mut().clear();
        let mut changed = Vec::new();
        let mut first = 0;
        let mut cursor = 0usize;
        for mut block in pending.blocks {
            let lines_len = block.end - block.front;
            let lines_start = first;
            first += lines_len;
            let mut kept: Vec<(usize, Kept)> = Vec::new();
            for offset in 0..lines_len {
                let pending_index = lines_start + offset;
                while let Some(fate) = fates.get(cursor).copied() {
                    let paired = match fate {
                        Fate::Same(p) => Some((p, Kept::Same(cursor))),
                        Fate::Changed(p) => Some((p, Kept::From(cursor))),
                        Fate::Skipped | Fate::New => None,
                    };
                    match paired {
                        Some((p, kept_kind)) if p == pending_index => {
                            kept.push((offset, kept_kind));
                            cursor += 1;
                            break;
                        }
                        Some((p, _)) if p > pending_index => break,
                        Some(_) => cursor += 1,
                        None => cursor += 1,
                    }
                }
            }
            let (Some(&(first_offset, _)), Some(&(last_offset, _))) = (kept.first(), kept.last())
            else {
                self.discard(block);
                continue;
            };
            if last_offset - first_offset + 1 == kept.len()
                && kept.iter().all(|(_, kept)| matches!(kept, Kept::Same(_)))
            {
                // One run, unchanged: the body stays, and so does the count
                // of its rows when no line left.
                let counted = kept.len() == lines_len
                    && pending
                        .trimmed
                        .is_none_or(|trimmed| trimmed.made != block.made);
                block.front += first_offset;
                block.end -= lines_len - 1 - last_offset;
                block.trim_open();
                block.refresh_units();
                self.adopt(block, counted);
                continue;
            }
            self.keep_kept(block, kept, &cycle, &locate, &mut changed);
        }
        let mut next = pending.end;
        for (i, fate) in fates.iter().enumerate() {
            if *fate == Fate::New {
                let (at, index) = locate(i);
                let source = &cycle[at];
                let Some(shape) = source.shape_cached(&self.cache, index) else {
                    next += 1;
                    continue;
                };
                self.push_stored(source, index, next, shape.cells());
                next += 1;
            }
        }
        for block in cycle {
            self.discard(block);
        }
        self.cut = cut;
        Closed::Matched { next, changed }
    }

    /// Keeps one pending block's matched lines after the unchanged fast path
    /// did not apply. A single edited run can share its unchanged sides.
    /// Multiple runs would each close a tiny block, so repack them together
    /// when the original lines are available without reading from disk.
    fn keep_kept(
        &mut self,
        block: Block,
        kept: Vec<(usize, Kept)>,
        cycle: &VecDeque<Block>,
        locate: &impl Fn(usize) -> (usize, usize),
        changed: &mut Vec<LineNo>,
    ) {
        let cold = block.source().is_err();
        if block.has_record() {
            let scattered = kept
                .chunk_by(|a, b| matches!(a.1, Kept::From(_)) == matches!(b.1, Kept::From(_)))
                .filter(|run| matches!(run[0].1, Kept::From(_)))
                .nth(1)
                .is_some();
            // The reprint hash omits styled gaps of wide units. Only simple
            // lines of the same arrival weight can stand in for a cold body.
            let reusable = || kept.iter().all(|&(offset, fate)| {
                let Kept::Same(incoming) = fate else { return true };
                let (at, index) = locate(incoming);
                let source = &cycle[at];
                source.source().is_ok()
                    && !source.shape(index).has_unit()
                    && source.arrival(index) == block.arrival(block.front + offset)
            });
            if !scattered || (cold && (block.has_units() || !reusable())) {
                self.keep_recorded(block, kept, cycle, locate, changed);
                return;
            }
        }
        for (offset, kept) in kept {
            let index = block.front + offset;
            let number = block.number(index);
            match kept {
                Kept::From(incoming) => {
                    self.keep_changed(number, incoming, cycle, locate, changed);
                }
                Kept::Same(incoming) => {
                    let (source, index) = if cold {
                        let (at, index) = locate(incoming);
                        (&cycle[at], index)
                    } else {
                        (&block, index)
                    };
                    self.push_stored(source, index, number, source.shape(index).cells());
                }
            }
        }
        self.discard(block);
    }

    /// Keeps a recorded block's Same lines as fragments of its shared record,
    /// in order, and writes Changed lines from the reprint between them.
    fn keep_recorded(
        &mut self,
        block: Block,
        kept: Vec<(usize, Kept)>,
        cycle: &VecDeque<Block>,
        locate: &impl Fn(usize) -> (usize, usize),
        changed: &mut Vec<LineNo>,
    ) {
        let base = block.base;
        let front = block.front;
        let mut runs: Vec<Range<usize>> = Vec::new();
        let mut at = 0;
        while at < kept.len() {
            let (offset, kept_kind) = kept[at];
            if !matches!(kept_kind, Kept::Same(_)) {
                at += 1;
                continue;
            }
            let start = front + offset;
            let mut end = start + 1;
            at += 1;
            while at < kept.len() {
                let (offset, kept_kind) = kept[at];
                if matches!(kept_kind, Kept::Same(_)) && front + offset == end {
                    end += 1;
                    at += 1;
                } else {
                    break;
                }
            }
            runs.push(start..end);
        }
        if runs.is_empty() {
            for (offset, kept) in kept {
                let Kept::From(incoming) = kept else {
                    continue;
                };
                let number = base + (front + offset) as u64;
                self.keep_changed(number, incoming, cycle, locate, changed);
            }
            self.discard(block);
            return;
        }
        let mut fragments = block.fragment(&runs).into_iter().peekable();
        for (offset, kept) in kept {
            let index = front + offset;
            let number = base + index as u64;
            match kept {
                Kept::Same(_) => {
                    if fragments
                        .peek()
                        .is_some_and(|fragment| fragment.front == index)
                    {
                        let fragment = fragments.next().expect("the fragment is waiting");
                        self.adopt(fragment, false);
                    }
                }
                Kept::From(incoming) => {
                    self.keep_changed(number, incoming, cycle, locate, changed);
                }
            }
        }
        debug_assert!(fragments.next().is_none(), "every fragment is adopted");
    }

    /// Writes `number` from incoming line `incoming`'s printed content.
    fn keep_changed(
        &mut self,
        number: u64,
        incoming: usize,
        cycle: &VecDeque<Block>,
        locate: &impl Fn(usize) -> (usize, usize),
        changed: &mut Vec<LineNo>,
    ) {
        changed.push(LineNo(number));
        let (at, index) = locate(incoming);
        let source = &cycle[at];
        let Some(shape) = source.shape_cached(&self.cache, index) else {
            return;
        };
        self.push_stored(source, index, number, shape.cells());
    }

    /// Encodes line `index` of `block` as `number` directly from its stored
    /// bytes up to `end` cells, without laying rows out; a shortened prefix
    /// caps the source arrival by its rows at the write width.
    fn push_stored(&mut self, block: &Block, index: usize, number: u64, end: u32) -> bool {
        if !body::available(&self.cache, block) {
            return false;
        }
        self.push_line(
            Line::Stored {
                source: block,
                index,
                end,
            },
            number,
        )
        .is_some()
    }

    /// Takes `block`, a pending one, back as the newest held block, its
    /// rows summed anew at the width it is laid out at unless `counted`: its
    /// sum is of the very lines it holds. A Simple one whose forms are not
    /// in memory is laid out as wide as its longest line instead, where each
    /// line is a row: no sum stands that was not counted.
    fn adopt(&mut self, mut block: Block, counted: bool) {
        close_newest(&mut self.blocks, &mut self.unpacked, &mut self.resident);
        let held = block.front..block.end;
        if let Some(max_cells) = block.simple_max_cells() {
            let max_cells = max_cells as usize;
            if block.laid >= max_cells {
                block.rows = held.len() as u64;
            } else if !counted {
                match self.cache.shapes(block.made) {
                    Some(shapes) => {
                        block.rows = count_shapes(shapes, held.clone(), block.laid);
                    }
                    None => (block.laid, block.rows) = (max_cells, held.len() as u64),
                }
            }
        } else {
            block.rows = held
                .clone()
                .map(|index| u64::from(block.rows(index)))
                .sum();
        }
        if block.laid != self.width {
            self.stale += 1;
        }
        self.rows += block.rows;
        self.arrival += held
            .map(|index| u64::from(block.arrival(index)))
            .sum::<u64>();
        self.lines += block.end - block.front;
        self.blocks.push_back(block);
        self.stale_shift += self.stale_shift_at(self.blocks.len() - 1);
    }

    /// The invariants the fuzzing checks: the sums agree with the lines,
    /// numbers rise, every block holds a line, no block holds more than a
    /// block's lines, and only the last is open. A block's lines are
    /// numbered from its base by their index, so a record's lie in
    /// `base..base + lines`, its fragments keep its base and only they share
    /// its `made`: whatever stands between two fragments — lines a reprint
    /// wrote anew — is numbered inside the record too, as numbers rise.
    #[cfg(test)]
    pub(crate) fn check(&self) -> Result<(), String> {
        use super::block::tests::{index_owners, recorded_index_ptr};
        use super::line::row_starts;

        let (mut rows, mut arrival, mut lines) = (0, 0, 0);
        let mut next = None;
        for (at, block) in self.blocks.iter().enumerate() {
            block.check(at, at + 1 == self.blocks.len())?;
            if block.base.checked_add(block.len() as u64).is_none() {
                return Err(format!(
                    "block {at} lines from {} pass the last number",
                    block.base
                ));
            }
            if next.is_some_and(|next| block.number(block.front) < next) {
                return Err(format!("block {at}'s numbers go back"));
            }
            next = Some(block.end_number());
            if let Some(max_cells) = block.simple_max_cells() {
                if block.laid >= max_cells as usize {
                    let expected = (block.end - block.front) as u64;
                    if block.rows != expected {
                        return Err(format!(
                            "block {at} simple rows {} instead of {expected}",
                            block.rows
                        ));
                    }
                } else if let Some(shapes) = self.cache.peek_shapes(block.made) {
                    let mut expected =
                        count_shapes(shapes, block.front..block.end, block.laid);
                    if at == 0 {
                        if let Some(trimmed) = self
                            .trimmed
                            .as_ref()
                            .filter(|trimmed| trimmed.made == block.made)
                        {
                            expected += count_shapes(
                                shapes,
                                trimmed.from..block.front,
                                block.laid,
                            );
                        }
                    }
                    if block.rows != expected {
                        return Err(format!(
                            "block {at} simple counts {} rows of {expected}",
                            block.rows
                        ));
                    }
                }
            } else {
                let block_rows: u64 = (block.front..block.end)
                    .map(|index| u64::from(block.rows(index)))
                    .sum();
                if block_rows != block.rows {
                    return Err(format!(
                        "block {at} counts {} rows of {block_rows}",
                        block.rows
                    ));
                }
            }
            rows += block.rows;
            arrival += (block.front..block.end)
                .map(|index| u64::from(block.arrival(index)))
                .sum::<u64>();
            lines += block.end - block.front;
        }
        if (rows, arrival, lines) != (self.rows, self.arrival, self.lines) {
            return Err(format!(
                "the store counts {:?} for {:?}",
                (self.rows, self.arrival, self.lines),
                (rows, arrival, lines)
            ));
        }
        let stale = self
            .blocks
            .iter()
            .filter(|block| block.laid != self.width)
            .count();
        if stale != self.stale {
            return Err(format!(
                "the store counts {} blocks of another width for {stale}",
                self.stale
            ));
        }
        let shift: i64 = (0..self.blocks.len())
            .map(|at| self.stale_shift_at(at))
            .sum();
        if shift != self.stale_shift {
            return Err(format!(
                "the store shifts their rows by {} for {shift}",
                self.stale_shift
            ));
        }
        self.check_sums()?;
        if let Some(spill) = &self.spill {
            let block = self
                .blocks
                .iter()
                .chain(
                    self.pending
                        .iter()
                        .flat_map(|pending| pending.blocks.iter()),
                )
                .find(|block| spill.made() == block.made);
            if let Some(block) = block {
                if block.has_record() {
                    return Err(format!(
                        "spill cell points to a recorded block {}",
                        spill.made()
                    ));
                }
                if block.refused() {
                    return Err(format!(
                        "spill cell points to a refused block {}",
                        spill.made()
                    ));
                }
            }
        }
        if let Some(pending) = &self.pending {
            for (at, block) in pending.blocks.iter().enumerate() {
                block.check_refused(at)?;
            }
        }
        let all: Vec<&Block> = self
            .blocks
            .iter()
            .chain(
                self.pending
                    .iter()
                    .flat_map(|pending| pending.blocks.iter()),
            )
            .collect();
        for (at, block) in all.iter().enumerate() {
            if all[..at].iter().any(|earlier| earlier.made == block.made) {
                continue;
            }
            let group: Vec<&Block> = all
                .iter()
                .copied()
                .filter(|other| other.made == block.made)
                .collect();
            let Some(ptr) = recorded_index_ptr(block) else {
                if group.len() == 1 {
                    continue;
                }
                return Err(format!(
                    "block {} made {} is shared without a record",
                    block.number(block.front),
                    block.made
                ));
            };
            let mut previous_end = None;
            for member in &group {
                if recorded_index_ptr(member) != Some(ptr) {
                    return Err(format!(
                        "block {} made {} does not share the recorded index",
                        member.number(member.front),
                        member.made
                    ));
                }
                if member.base != block.base {
                    return Err(format!(
                        "block {} made {} has base {} instead of {}",
                        member.number(member.front),
                        member.made,
                        member.base,
                        block.base
                    ));
                }
                if member.front >= member.end {
                    return Err(format!(
                        "block {} made {} has empty range {}..{}",
                        member.number(member.front),
                        member.made,
                        member.front,
                        member.end
                    ));
                }
                if previous_end.is_some_and(|end| member.front < end) {
                    return Err(format!(
                        "block {} made {} has range {}..{} overlapping or descending",
                        member.number(member.front),
                        member.made,
                        member.front,
                        member.end
                    ));
                }
                previous_end = Some(member.end);
            }
            let owners = index_owners(block).expect("a recorded block has an index");
            if owners != group.len() {
                return Err(format!(
                    "block {} made {} has {owners} index owners for {} blocks",
                    block.number(block.front),
                    block.made,
                    group.len()
                ));
            }
        }
        let recorded: BTreeMap<Reserve, u64> = all
            .iter()
            .filter_map(|block| Some((block.recorded_reserve()?, block.base)))
            .collect();
        if recorded != self.recorded {
            return Err(format!(
                "the store knows the records {:?} for {recorded:?}",
                self.recorded
            ));
        }
        let sizes: BTreeMap<Reserve, u64> = all
            .iter()
            .filter_map(|block| block.recorded())
            .map(|recorded| (recorded.reserve, recorded.descriptor.record_len))
            .collect();
        let bytes: u64 = sizes.values().sum();
        if bytes != self.recorded_bytes {
            return Err(format!(
                "the store counts {} bytes of records for {bytes}",
                self.recorded_bytes
            ));
        }
        // The candidates that look by number agree with the passes over every
        // block: each block's record, and where the fragments of the records
        // held from each block on begin. Each block's own made is looked up
        // in an ordered map, O(log R) for R records held.
        let mut held: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for (at, block) in self.blocks.iter().enumerate() {
            held.entry(block.made).or_default().push(at);
        }
        for (at, block) in self.blocks.iter().enumerate() {
            let held = &held[&block.made];
            let found: Vec<usize> = self
                .record_blocks(block.made, block.base, block.len())
                .collect();
            if found != *held {
                return Err(format!(
                    "block {at} made {} is found at {found:?}, held at {held:?}",
                    block.made
                ));
            }
            let (bounded, whole) = (
                self.record_fragment_start(at),
                self.record_fragment_start_whole(at),
            );
            if bounded != whole {
                return Err(format!(
                    "the records from block {at} begin at {bounded}, not {whole}"
                ));
            }
        }
        if let Some(last) = self.blocks.back().map(|block| block.end_number() - 1) {
            if last >= self.high {
                return Err(format!("line {last} at or past high {}", self.high));
            }
        }
        if self.clip.is_some() && self.pending.is_some() {
            return Err("a deferred prefix stands while lines are pending".to_string());
        }
        if let Some(trimmed) = &self.trimmed {
            let head = self
                .blocks
                .front()
                .ok_or_else(|| "trimmed rows stand without a held line".to_string())?;
            if head.made != trimmed.made {
                return Err(format!(
                    "trimmed record {} is not head {}",
                    trimmed.made, head.made
                ));
            }
            let Some(max_cells) = head.simple_max_cells() else {
                return Err("trimmed rows stand on a non-simple block".to_string());
            };
            if head.laid >= max_cells as usize {
                return Err(format!(
                    "trimmed rows stand at width {} not below {max_cells}",
                    head.laid
                ));
            }
            if trimmed.from >= head.front || head.front >= head.end {
                return Err(format!(
                    "trimmed rows {}..{} outside head {}..{}",
                    trimmed.from, head.front, head.front, head.end
                ));
            }
        }
        if let Some(clip) = self.clip {
            let Clip { k, free, owed } = clip;
            let last = self
                .blocks
                .back()
                .ok_or_else(|| "a deferred prefix stands without a held line".to_string())?;
            let index = last.end - 1;
            let shape = if last.simple_max_cells().is_some() {
                let shapes = self
                    .cache
                    .peek_shapes(last.made)
                    .ok_or_else(|| "a clip on a simple block lacks resident forms".to_string())?;
                shapes[index]
            } else {
                last.shape(index)
            };
            if k == 0 || k >= shape.cells() {
                return Err(format!(
                    "the deferred prefix {k} is outside the {} cells of line {}",
                    shape.cells(),
                    last.number(index)
                ));
            }
            let free_in_width = usize::try_from(free)
                .ok()
                .is_some_and(|free| free <= last.laid);
            if free > k || !free_in_width {
                return Err(format!(
                    "the deferred prefix {k} has {free} free cells outside k and width {}",
                    last.laid
                ));
            }
            let arrival = last.arrival(index);
            // Without a unit every row but the last is full; with one the
            // line's own breaks tell.
            let (on_row, came, rows) = if shape.has_unit() {
                let body = body::peek(&self.cache, last)
                    .map_err(|_| "a clip on a unit line lacks its body".to_string())?;
                let line = body.view().line(index);
                let whole = LinePrefix::all(shape);
                let head = LinePrefix::new(shape, k);
                (
                    LineText::new(line, whole).boundary(k).is_some()
                        && row_starts(line, whole, last.laid).any(|start| start == k),
                    row_starts(line, head, usize::from(shape.width())).count() as u32,
                    row_starts(line, head, last.laid).count() as u32,
                )
            } else {
                (
                    last.laid > 0 && (k as usize).is_multiple_of(last.laid),
                    k.div_ceil(u32::from(shape.width())),
                    count_line(shape, k, None, index, last.laid),
                )
            };
            if !on_row {
                return Err(format!(
                    "the deferred prefix {k} is not on a row at width {}",
                    last.laid
                ));
            }
            let head = arrival.min(came);
            if owed != arrival - head {
                return Err(format!(
                    "the deferred prefix {k} owes {owed} of {arrival} rows and counts {head}"
                ));
            }
            if last.simple_max_cells().is_none() && last.rows(index) != rows {
                return Err(format!(
                    "the deferred prefix of line {} displays {} rows for {rows}",
                    last.number(index),
                    last.rows(index)
                ));
            }
        }
        Ok(())
    }
}

/// What the frame's close makes of a pending line it keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kept {
    /// Unchanged, paired with incoming line at this position.
    Same(usize),
    /// The line with incoming line `i`'s content.
    From(usize),
}

/// What a view shows of the history: the first and the last line view
/// `view` shows — numbers, which are the same at every width.
#[derive(Clone, Copy)]
struct Window {
    view: u64,
    first: u64,
    last: u64,
}

/// The closed plain block of `blocks` that `key` names (`Block::key`), by
/// index. Found by number: its lines leave from its ends alone, so no other
/// block's lines stand past its base and before its own. O(log B).
fn closed_at(blocks: &VecDeque<Block>, key: (u64, u64)) -> Option<usize> {
    let at = blocks.partition_point(|block| block.end_number() <= key.0);
    (blocks.get(at)?.key() == key).then_some(at)
}

/// The blocks of `blocks` within the `lines` numbers from `base`
/// ([`LineStore::record_span`]).
fn span_in(blocks: &VecDeque<Block>, base: u64, lines: usize) -> Range<usize> {
    let end = base.saturating_add(lines as u64);
    let from = blocks.partition_point(|block| block.end_number() <= base);
    let to = blocks.partition_point(|block| block.number(block.front) < end);
    from..to.max(from)
}

/// Closes the newest of `blocks` if it is open: it is `unpacked` and
/// `resident` then.
fn close_newest(
    blocks: &mut VecDeque<Block>,
    unpacked: &mut BTreeSet<(u64, u64)>,
    resident: &mut BTreeSet<(u64, u64)>,
) {
    let Some(last) = blocks.back_mut() else {
        return;
    };
    if last.closed_body().is_some() {
        return;
    }
    last.close();
    if last.closed_body().is_some() {
        unpacked.insert(last.key());
        resident.insert(last.key());
    }
}

/// Whether a window shows a line of `block`.
fn shown(block: &Block, windows: &[Window]) -> bool {
    windows
        .iter()
        .any(|window| block.number(block.front) <= window.last && block.end_number() > window.first)
}

/// Line `index` of `block` laid out at `width` up to its cell `end`, all of
/// it without one, its body read through the cache.
fn line_rows_until(
    cache: &mut Cache,
    block: &Block,
    index: usize,
    end: Option<u32>,
    width: usize,
) -> Result<Vec<Row>, Need> {
    let read = body::take_block(cache, block)?;
    let view = read.bytes.view();
    let mut rows = Vec::new();
    let (line, shape) = body::line(block, &view, read.shapes, index);
    layout(
        line,
        end.map_or(LinePrefix::all(shape), |end| LinePrefix::new(shape, end)),
        view.palette(),
        width,
        0,
        &mut rows,
        &mut Vec::new(),
    );
    Ok(rows)
}

/// The deferred prefix boundary, when `index` of `block` is the newest
/// held line of the last block and `clip` is set.
fn clipped_end(
    clip: Option<Clip>,
    blocks: &VecDeque<Block>,
    block: &Block,
    index: usize,
) -> Option<u32> {
    let clip = clip?;
    let last = blocks.back()?;
    (last.made == block.made && last.end == block.end && index.checked_add(1) == Some(block.end))
        .then_some(clip.k)
}

#[cfg(test)]
mod exact_tests;
#[cfg(test)]
mod scan_protected_tests;
#[cfg(test)]
mod tests;
