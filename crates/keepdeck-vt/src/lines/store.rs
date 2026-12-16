//! The history: lines that left the main screen, in blocks, numbered for
//! good, counted against the history limit by the rows they arrived in, and
//! laid out when read — at the store's width, or at any other a view reads
//! them at. Their rows at the store's width are kept by line; at one other
//! width by block, counted when read and kept while the block holds the
//! same lines. Its closed blocks outside the views' windows — one window a
//! view, each kept until the frame closes — are handed out to be packed,
//! and read through a cache once packed.

use std::collections::VecDeque;
use std::ops::{ControlFlow, Range};
use std::sync::Arc;

#[cfg(test)]
use super::block::BLOCK_LINES;
use super::block::{Block, BlockView, Body, Counted};
use super::line::{layout, rows_at, GeometryLine, LineHeader, LineText};
use super::pack::{Cache, PackJob, Packed, Unpacked};
use super::reconcile::{reconcile_streaming, Fate, PendingHashes};
use super::{LineNo, Toward};
use crate::Row;

/// The session's reservation for one block to be spilled to disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reserve {
    pub session: u64,
    pub generation: u64,
    pub id: u64,
}

/// How a spill job was ended on the history's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finished {
    Cancelled,
    Stale,
}

/// One packed block handed out for spilling.
pub struct SpillJob {
    made: u64,
    attempt: u64,
    reserve: Reserve,
    base: u64,
    geometry: Box<[GeometryLine]>,
    packed: Arc<Packed>,
}

impl SpillJob {
    pub fn reserve(&self) -> Reserve {
        self.reserve
    }

    pub(crate) fn base(&self) -> u64 {
        self.base
    }

    pub(crate) fn geometry(&self) -> &[GeometryLine] {
        &self.geometry
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.packed.bytes
    }
}

struct Spill {
    made: u64,
    attempt: u64,
    reserve: Reserve,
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
            for header in &block.headers[block.front..block.end] {
                visit(at, header.hash);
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
    /// The held lines' rows at `width`.
    rows: u64,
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
    /// The next block's serial.
    made: u64,
    /// The windows the views shown since the frame's last close show, one
    /// a view: their blocks are not packed.
    windows: Vec<Window>,
    /// The packed blocks' bodies read last, unpacked.
    cache: Cache,
    /// The one spill job in flight, if any.
    spill: Option<Spill>,
    /// Monotonic spill attempt counter.
    attempt: u64,
}

/// The history ED3 or RIS set aside: matched to the reprint when the frame
/// closes.
struct Pending {
    blocks: VecDeque<Block>,
    /// Every pending number is below it: the ring's first line's number
    /// when the history was set aside.
    end: u64,
    cut: bool,
}

/// A line taken back off the store's tail.
pub(crate) struct Pulled {
    pub(crate) number: u64,
    /// Its rows at the store's width.
    pub(crate) rows: Vec<Row>,
    pub(crate) arrival: u32,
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

impl LineStore {
    pub(crate) fn new(limit: usize, width: usize) -> Self {
        Self {
            blocks: VecDeque::new(),
            limit,
            width,
            rows: 0,
            arrival: 0,
            lines: 0,
            high: 0,
            cut: false,
            pending: None,
            made: 0,
            windows: Vec::new(),
            cache: Cache::default(),
            spill: None,
            attempt: 0,
        }
    }

    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    /// A new limit: a lower one is applied by the caller's `fit`; a higher
    /// one keeps everything, and the history is no longer full.
    pub(crate) fn set_limit(&mut self, limit: usize) {
        if limit > self.limit {
            self.cut = false;
        }
        self.limit = limit;
    }

    /// The held lines' rows at `width`: kept at the store's width, and at
    /// another as its blocks are counted (`count`).
    pub(crate) fn rows_at(&self, width: usize) -> u64 {
        if width == self.width {
            return self.rows;
        }
        self.blocks
            .iter()
            .map(|block| self.block_rows(block, width))
            .sum()
    }

    /// The held lines' rows at the widths they arrived at, as the
    /// invariants and the reference read them.
    #[cfg(test)]
    pub(crate) fn arrival(&self) -> u64 {
        self.arrival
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
        self.high = self.high.max(number + 1);
        if !self.blocks.back().is_some_and(|block| block.takes(number)) {
            if let Some(last) = self.blocks.back_mut() {
                last.close();
            }
            self.blocks.push_back(Block::new(number, self.made));
            self.made += 1;
        }
        let width = self.width;
        let block = self.blocks.back_mut().expect("a block takes the line");
        let Body::Open(builder) = &mut block.body else {
            unreachable!("the block that takes a line is open")
        };
        let mut header = builder.push(rows);
        let full = builder.is_full();
        header.arrival = arrival.unwrap_or(header.arrival);
        header.rows = if usize::from(header.width) == width {
            rows.len() as u32
        } else {
            let view = builder.view();
            rows_at(&header, view.line(block.end).layout, width)
        };
        block.headers.push(header);
        block.end += 1;
        block.rows += u64::from(header.rows);
        self.rows += u64::from(header.rows);
        self.arrival += u64::from(header.arrival);
        self.lines += 1;
        if full {
            block.close();
        }
    }

    /// Evicts the oldest lines while the history and `open` more rows are
    /// over the limit. Returns how many of the `open` rows must go too when
    /// no stored line is left.
    pub(crate) fn fit(&mut self, open: usize) -> usize {
        let limit = self.limit as u64;
        while self.arrival + open as u64 > limit && self.lines > 0 {
            self.evict();
        }
        let over = (self.arrival + open as u64).saturating_sub(limit) as usize;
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

    /// Whether line `number` is held.
    pub(crate) fn holds(&self, number: u64) -> bool {
        self.blocks
            .iter()
            .any(|block| number >= block.number(block.front) && number < block.end_number())
    }

    /// The oldest held line leaves, in O(1): its block with its last line.
    fn evict(&mut self) {
        let block = self.blocks.front_mut().expect("a held line");
        let header = block.headers[block.front];
        block.front += 1;
        block.rows -= u64::from(header.rows);
        self.rows -= u64::from(header.rows);
        self.arrival -= u64::from(header.arrival);
        self.lines -= 1;
        self.cut = true;
        if block.front == block.end {
            let made = block.made;
            self.blocks.pop_front();
            self.cache.forget(made);
        }
    }

    /// Every held line leaves, as the limit drops them.
    pub(crate) fn evict_all(&mut self) {
        if self.lines > 0 {
            self.cut = true;
        }
        for block in self.blocks.drain(..) {
            self.cache.forget(block.made);
        }
        (self.rows, self.arrival, self.lines) = (0, 0, 0);
    }

    /// Takes the newest held line back, laid out at the store's width.
    pub(crate) fn pull(&mut self) -> Option<Pulled> {
        let width = self.width;
        let block = self.blocks.back_mut()?;
        let index = block.end - 1;
        let header = block.headers[index];
        let rows = line_rows(&mut self.cache, block, index, width);
        let number = block.number(index);
        block.end -= 1;
        block.rows -= u64::from(header.rows);
        block.trim_open();
        if block.front == block.end {
            let made = block.made;
            self.blocks.pop_back();
            self.cache.forget(made);
        }
        self.rows -= u64::from(header.rows);
        self.arrival -= u64::from(header.arrival);
        self.lines -= 1;
        Some(Pulled {
            number,
            rows,
            arrival: header.arrival,
        })
    }

    /// Lays every held line out at `width` from now on: only their rows are
    /// counted again.
    pub(crate) fn set_width(&mut self, width: usize) {
        if width == self.width {
            return;
        }
        self.width = width;
        self.rows = 0;
        for block in &mut self.blocks {
            let bytes = has_units(block).then(|| self.cache.take(block.made, &block.body));
            let view = bytes.as_ref().map(Unpacked::view);
            let mut rows = 0;
            for index in block.front..block.end {
                let header = &mut block.headers[index];
                header.rows = count_line(header, view.as_ref(), index, width);
                rows += u64::from(header.rows);
            }
            block.rows = rows;
            self.rows += rows;
        }
    }

    /// Counts the held lines' rows at `width`, another than the store's, a
    /// block at a time — only the blocks whose lines changed since they
    /// were last counted at it: growth, eviction and a line taken back
    /// change them. A block keeps the count of one other width. Bodies are
    /// read around the cache, so a count never pushes out the bodies a view
    /// shows.
    pub(crate) fn count(&mut self, width: usize) {
        if width == self.width {
            return;
        }
        for at in 0..self.blocks.len() {
            let block = &self.blocks[at];
            if block.counted(width).is_some() {
                continue;
            }
            let rows = self
                .lines_at(block, width)
                .map(|(_, rows)| u64::from(rows))
                .sum();
            let block = &mut self.blocks[at];
            block.other = Some(Counted {
                width,
                front: block.front,
                end: block.end,
                rows,
            });
        }
    }

    // --- Reading ------------------------------------------------------------

    /// `block`'s held rows at `width`: its own count at the store's width,
    /// the count kept at another — or, not counted at it, counted now.
    fn block_rows(&self, block: &Block, width: usize) -> u64 {
        if width == self.width {
            return block.rows;
        }
        block.counted(width).unwrap_or_else(|| {
            self.lines_at(block, width)
                .map(|(_, rows)| u64::from(rows))
                .sum()
        })
    }

    /// `block`'s held lines, each with its rows at `width`: the headers'
    /// at the store's width; at another laid out from the header, and from
    /// the body — read once, around the cache — for a line with a unit.
    fn lines_at<'a>(
        &'a self,
        block: &'a Block,
        width: usize,
    ) -> impl Iterator<Item = (usize, u32)> + 'a {
        let own = width == self.width;
        let bytes = (!own && has_units(block)).then(|| self.cache.peek(block.made, &block.body));
        (block.front..block.end).map(move |index| {
            let header = &block.headers[index];
            if own {
                return (index, header.rows);
            }
            let view = bytes.as_ref().map(Unpacked::view);
            (index, count_line(header, view.as_ref(), index, width))
        })
    }

    /// The block and line holding held row `row` at `width` (below
    /// `rows_at(width)`), and the row's place in its line.
    fn locate(&self, mut row: u64, width: usize) -> (usize, usize, u32) {
        for (at, block) in self.blocks.iter().enumerate() {
            let rows = self.block_rows(block, width);
            if row >= rows {
                row -= rows;
                continue;
            }
            for (index, rows) in self.lines_at(block, width) {
                let rows = u64::from(rows);
                if row < rows {
                    return (at, index, row as u32);
                }
                row -= rows;
            }
        }
        panic!("held row past the store's rows")
    }

    /// The held rows at `width` from `start` on, a line at a time: each
    /// line's number, its rows from the first asked and their first cells'
    /// offsets.
    pub(crate) fn rows_from(&self, start: u64, width: usize) -> StoredRows<'_> {
        let (at, index, skip) = if start < self.rows_at(width) {
            self.locate(start, width)
        } else {
            (self.blocks.len(), 0, 0)
        };
        StoredRows {
            store: self,
            width,
            at,
            index,
            skip,
            bytes: None,
        }
    }

    /// The index among the held rows at `width` of row `sub` of line
    /// `line` (its last row past them); the next held line's first row for
    /// a line not held, and `rows_at(width)` past the last.
    pub(crate) fn index_of(&self, line: u64, sub: u32, width: usize) -> u64 {
        let mut before = 0;
        for block in &self.blocks {
            if line >= block.end_number() {
                before += self.block_rows(block, width);
                continue;
            }
            for (index, rows) in self.lines_at(block, width) {
                let number = block.number(index);
                if number == line {
                    return before + u64::from(sub.min(rows - 1));
                }
                if number > line {
                    return before;
                }
                before += u64::from(rows);
            }
        }
        before
    }

    /// Visits the held lines from `from` (or the next held one that way)
    /// toward `toward`, until `visit` breaks; returns whether it did. A
    /// packed block is read through the cache.
    pub(crate) fn scan(
        &mut self,
        from: u64,
        toward: Toward,
        visit: &mut dyn FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let Self { blocks, cache, .. } = self;
        let mut each = |block: &Block, indices: &mut dyn Iterator<Item = usize>| {
            let mut indices = indices.peekable();
            if indices.peek().is_none() {
                // A block none of whose lines is visited is not unpacked.
                return ControlFlow::Continue(());
            }
            let bytes = cache.take(block.made, &block.body);
            let view = bytes.view();
            for index in indices {
                let text = LineText::new(view.line(index), &block.headers[index]);
                visit(LineNo(block.number(index)), &text)?;
            }
            ControlFlow::Continue(())
        };
        match toward {
            Toward::Newer => {
                for block in blocks.iter() {
                    let start = from.saturating_sub(block.base).max(block.front as u64);
                    each(block, &mut (start as usize..block.end))?;
                }
            }
            Toward::Older => {
                for block in blocks.iter().rev() {
                    let end = from
                        .saturating_add(1)
                        .saturating_sub(block.base)
                        .min(block.end as u64);
                    each(block, &mut (block.front..end as usize).rev())?;
                }
            }
        }
        ControlFlow::Continue(())
    }

    // --- Packing --------------------------------------------------------------

    /// View `view` (the caller's number for it), `width` wide, shows held
    /// rows `rows` at that width (counted first: `count`): the blocks
    /// holding their lines are unpacked into the cache, and not handed out
    /// to be packed while the window stands. One window a view, whatever
    /// its width: it replaces the one the view showed before, and an empty
    /// range removes it, as `forget_view` does; the frame's close forgets
    /// them all (`forget_windows`).
    pub(crate) fn show(&mut self, view: u64, width: usize, rows: Range<u64>) {
        self.forget_view(view);
        let end = rows.end.min(self.rows_at(width));
        if rows.start >= end {
            return;
        }
        let (first, first_index, _) = self.locate(rows.start, width);
        let (last, last_index, _) = self.locate(end - 1, width);
        self.windows.push(Window {
            view,
            first: self.blocks[first].number(first_index),
            last: self.blocks[last].number(last_index),
        });
        let Self { blocks, cache, .. } = self;
        for block in blocks.range(first..=last) {
            cache.take(block.made, &block.body);
        }
    }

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
        let block = blocks.iter_mut().rev().find(|block| {
            matches!(block.body, Body::Closed(_)) && !block.out && !shown(block, windows)
        })?;
        let Body::Closed(body) = &block.body else {
            unreachable!("a closed block was found")
        };
        block.out = true;
        Some(PackJob {
            made: block.made,
            body: Arc::clone(body),
        })
    }

    /// A packing comes back: the block it was made from keeps the packed
    /// body, if the store still has it — held or set aside — unpacked and
    /// not shown. A block a window shows now is handed out again once none
    /// does; a result for a block that is gone is dropped.
    pub(crate) fn install(&mut self, packed: Packed) {
        let Self {
            blocks,
            pending,
            windows,
            ..
        } = self;
        let pending = pending.iter_mut().flat_map(|pending| &mut pending.blocks);
        let Some(block) = blocks
            .iter_mut()
            .chain(pending)
            .find(|block| block.made == packed.made)
        else {
            return;
        };
        if !matches!(block.body, Body::Closed(_)) {
            return;
        }
        block.out = false;
        if !shown(block, windows) {
            block.body = Body::Packed(Arc::new(packed));
        }
    }

    /// Takes one packed block for spilling, if the spill cell is free, no
    /// frame lines are pending, and the block lies fully before the newest
    /// `keep` held lines.
    pub(crate) fn take_spill_job(&mut self, reserve: Reserve, keep: usize) -> Option<SpillJob> {
        if self.pending.is_some() || self.spill.is_some() || keep >= self.lines {
            return None;
        }
        let boundary = if keep == 0 {
            None
        } else {
            let rank = self.lines - keep;
            let mut seen = 0;
            let mut boundary = None;
            for block in &self.blocks {
                let held = block.end - block.front;
                if rank < seen + held {
                    boundary = Some(block.base + (block.front + rank - seen) as u64);
                    break;
                }
                seen += held;
            }
            Some(boundary?)
        };
        let old_enough = |block: &Block| match boundary {
            None => true,
            Some(boundary) => u64::try_from(block.headers.len())
                .ok()
                .and_then(|len| block.base.checked_add(len))
                .is_some_and(|end| end <= boundary),
        };
        let block = self
            .blocks
            .iter()
            .find(|block| matches!(block.body, Body::Packed(_)) && old_enough(block))?;
        let made = block.made;
        let base = block.base;
        let geometry: Box<[GeometryLine]> = block
            .headers
            .iter()
            .map(GeometryLine::from)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let packed = match &block.body {
            Body::Packed(packed) => Arc::clone(packed),
            _ => unreachable!("the selected block is packed"),
        };
        let attempt = self.attempt.checked_add(1)?;
        self.attempt = attempt;
        self.spill = Some(Spill {
            made,
            attempt,
            reserve,
        });
        Some(SpillJob {
            made,
            attempt,
            reserve,
            base,
            geometry,
            packed,
        })
    }

    /// Cancels one spill job if it is still the one in the cell.
    pub(crate) fn cancel_spill(&mut self, job: SpillJob) -> Finished {
        match &self.spill {
            Some(spill)
                if spill.made == job.made
                    && spill.attempt == job.attempt
                    && spill.reserve == job.reserve =>
            {
                self.spill = None;
                Finished::Cancelled
            }
            _ => Finished::Stale,
        }
    }

    // --- ED3, RIS and the frame's close ----------------------------------

    /// ED3 and RIS: the held lines are set aside as pending, every number
    /// below `end`; the store goes on empty. Nothing happens when it holds
    /// no line. Lines must not be pending already.
    pub(crate) fn set_aside(&mut self, end: u64) {
        debug_assert!(self.pending.is_none(), "one cycle at a time");
        if self.lines == 0 {
            return;
        }
        self.pending = Some(Pending {
            blocks: std::mem::take(&mut self.blocks),
            end,
            cut: self.cut,
        });
        (self.rows, self.arrival, self.lines, self.cut) = (0, 0, 0, false);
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
            for header in &block.headers[block.front..block.end] {
                incoming.push(header.hash);
            }
        }
        // No reprint: the pending lines are dropped without touching their
        // depth, so the peak does not grow with the history.
        if incoming.is_empty() {
            for block in &pending.blocks {
                self.cache.forget(block.made);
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
            for block in &pending.blocks {
                self.cache.forget(block.made);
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
        (self.rows, self.arrival, self.lines) = (0, 0, 0);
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
                        Fate::Same(p) => Some((p, Kept::Same)),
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
                self.cache.forget(block.made);
                continue;
            };
            if last_offset - first_offset + 1 == kept.len()
                && kept.iter().all(|(_, kept)| matches!(kept, Kept::Same))
            {
                // One run, unchanged: the body stays.
                block.front += first_offset;
                block.end -= lines_len - 1 - last_offset;
                block.trim_open();
                self.adopt(block);
                continue;
            }
            // Written again, each kept line laid out at its own width.
            for (offset, kept) in kept {
                let index = block.front + offset;
                let number = block.number(index);
                let (rows, arrival) = match kept {
                    Kept::From(i) => {
                        changed.push(LineNo(number));
                        let (at, index) = locate(i);
                        own_rows(&mut self.cache, &cycle[at], index)
                    }
                    Kept::Same => own_rows(&mut self.cache, &block, index),
                };
                self.push(&rows, number, Some(arrival));
            }
            self.cache.forget(block.made);
        }
        let mut next = pending.end;
        for (i, fate) in fates.iter().enumerate() {
            if *fate == Fate::New {
                let (at, index) = locate(i);
                let (rows, arrival) = own_rows(&mut self.cache, &cycle[at], index);
                self.push(&rows, next, Some(arrival));
                next += 1;
            }
        }
        for block in &cycle {
            self.cache.forget(block.made);
        }
        self.cut = cut;
        Closed::Matched { next, changed }
    }

    /// Takes `block`, a pending one, back as the newest held block.
    fn adopt(&mut self, mut block: Block) {
        if let Some(last) = self.blocks.back_mut() {
            last.close();
        }
        let headers = &block.headers[block.front..block.end];
        block.rows = headers.iter().map(|header| u64::from(header.rows)).sum();
        self.rows += block.rows;
        self.arrival += headers
            .iter()
            .map(|header| u64::from(header.arrival))
            .sum::<u64>();
        self.lines += headers.len();
        self.blocks.push_back(block);
    }

    /// The invariants the fuzzing checks: the sums agree with the lines,
    /// numbers rise, every block holds a line, no block holds more than a
    /// block's lines, and only the last is open.
    #[cfg(test)]
    pub(crate) fn check(&self) -> Result<(), String> {
        let (mut rows, mut arrival, mut lines) = (0, 0, 0);
        let mut next = None;
        for (at, block) in self.blocks.iter().enumerate() {
            if block.front >= block.end || block.end > block.headers.len() {
                return Err(format!(
                    "block {at} holds {}..{} of {}",
                    block.front,
                    block.end,
                    block.headers.len()
                ));
            }
            if block.headers.len() > BLOCK_LINES {
                return Err(format!("block {at} has {} lines", block.headers.len()));
            }
            if at + 1 < self.blocks.len() && matches!(block.body, Body::Open(_)) {
                return Err(format!("block {at} is open before the last"));
            }
            if next.is_some_and(|next| block.number(block.front) < next) {
                return Err(format!("block {at}'s numbers go back"));
            }
            next = Some(block.end_number());
            let headers = &block.headers[block.front..block.end];
            let block_rows: u64 = headers.iter().map(|header| u64::from(header.rows)).sum();
            if block_rows != block.rows {
                return Err(format!(
                    "block {at} counts {} rows of {block_rows}",
                    block.rows
                ));
            }
            rows += block_rows;
            arrival += headers
                .iter()
                .map(|header| u64::from(header.arrival))
                .sum::<u64>();
            lines += headers.len();
        }
        if (rows, arrival, lines) != (self.rows, self.arrival, self.lines) {
            return Err(format!(
                "the store counts {:?} for {:?}",
                (self.rows, self.arrival, self.lines),
                (rows, arrival, lines)
            ));
        }
        if let Some(last) = self.blocks.back().map(|block| block.end_number() - 1) {
            if last >= self.high {
                return Err(format!("line {last} at or past high {}", self.high));
            }
        }
        Ok(())
    }
}

/// What the frame's close makes of a pending line it keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kept {
    /// The line as it was.
    Same,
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

/// Whether a window shows a line of `block`.
fn shown(block: &Block, windows: &[Window]) -> bool {
    windows
        .iter()
        .any(|window| block.number(block.front) <= window.last && block.end_number() > window.first)
}

/// Whether a held line of `block` holds a unit: only such a line's rows at
/// another width are counted from its body.
fn has_units(block: &Block) -> bool {
    block.headers[block.front..block.end]
        .iter()
        .any(LineHeader::has_unit)
}

/// Line `index`'s rows at `width`: from its header alone, or with its
/// layout too when it holds a unit — `body` is its block's, given when a
/// held line of the block holds one.
fn count_line(
    header: &LineHeader,
    body: Option<&BlockView<'_>>,
    index: usize,
    width: usize,
) -> u32 {
    let layout = match body {
        Some(view) if header.has_unit() => view.line(index).layout,
        _ => &[],
    };
    rows_at(header, layout, width)
}

/// Line `index` of `block` laid out at `width`, its body read through the
/// cache.
fn line_rows(cache: &mut Cache, block: &Block, index: usize, width: usize) -> Vec<Row> {
    let bytes = cache.take(block.made, &block.body);
    let view = bytes.view();
    let mut rows = Vec::new();
    layout(
        view.line(index),
        &block.headers[index],
        view.palette(),
        width,
        &mut rows,
        &mut Vec::new(),
    );
    rows
}

/// Line `index` of `block` laid out at the width it was read at — the rows
/// it was stored from — and the rows it arrived in.
fn own_rows(cache: &mut Cache, block: &Block, index: usize) -> (Vec<Row>, u32) {
    let header = block.headers[index];
    let rows = line_rows(cache, block, index, usize::from(header.width));
    (rows, header.arrival)
}

/// The store's held rows at a width from a start, one line at a time.
pub(crate) struct StoredRows<'a> {
    store: &'a LineStore,
    /// The width the lines are laid out at.
    width: usize,
    at: usize,
    index: usize,
    /// The rows of the next line to leave out.
    skip: u32,
    /// Block `at`'s bytes, once its first line is read: a packed body the
    /// cache does not hold is unpacked once for the walk.
    bytes: Option<Unpacked<'a>>,
}

impl StoredRows<'_> {
    /// The next line's number, its rows from the first asked, and each row's
    /// first cell's offset in the line, appended to `rows` and `starts`;
    /// `None` past the last.
    pub(crate) fn next_line(
        &mut self,
        rows: &mut Vec<Row>,
        starts: &mut Vec<u32>,
    ) -> Option<(u64, u32)> {
        let store = self.store;
        let block = store.blocks.get(self.at)?;
        let (index, skip) = (self.index, std::mem::take(&mut self.skip));
        let (from_rows, from_starts) = (rows.len(), starts.len());
        let view = self
            .bytes
            .get_or_insert_with(|| store.cache.peek(block.made, &block.body))
            .view();
        layout(
            view.line(index),
            &block.headers[index],
            view.palette(),
            self.width,
            rows,
            starts,
        );
        rows.drain(from_rows..from_rows + skip as usize);
        starts.drain(from_starts..from_starts + skip as usize);
        self.index += 1;
        if self.index >= block.end {
            self.bytes = None;
            self.at += 1;
            self.index = self
                .store
                .blocks
                .get(self.at)
                .map_or(0, |block| block.front);
        }
        Some((block.number(index), skip))
    }
}

#[cfg(test)]
mod tests;
