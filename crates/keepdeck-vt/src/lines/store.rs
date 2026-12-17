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

use super::block::{count_line, Block, Counted, Input, Prefix};
use super::line::{layout, LinePrefix, LineText};
use super::pack::{Cache, PackJob, Packed, Unpacked};
use super::reconcile::{reconcile_streaming, Fate, PendingHashes};
use super::{LineNo, Need, Scratch, Toward};
use crate::Row;

mod body;
mod partial;
mod release;
mod spill;
pub use spill::{Finished, ReadJob, Receipt, Refusal, Reserve, SpillJob};
use spill::{Read, Spill};

enum Line<'a> {
    Rows(&'a [Row], Option<u32>),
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
    /// The deferred prefix boundary and its trailing empty cells of the
    /// newest held line while its tail has been returned and its original
    /// shape, arrival, bytes and serial stand; reading sees its prefix, and
    /// a change seals it first.
    clip: Option<Clip>,
    /// The next block's serial.
    made: u64,
    /// The windows the views shown since the frame's last close show, one
    /// a view: their blocks are not packed.
    windows: Vec<Window>,
    /// The packed blocks' bodies read last, unpacked.
    cache: Cache,
    /// The one spill job in flight, if any.
    spill: Option<Spill>,
    /// The one read job in flight, if any.
    read: Option<Read>,
    /// Monotonic spill attempt counter.
    attempt: u64,
}

/// The history ED3 or RIS set aside: matched to the reprint when the frame
/// closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clip {
    /// The physical cell boundary `k` of the newest held line.
    k: u32,
    /// The empty cells immediately before `k` at the end of its last row,
    /// capped by the store's width.
    free: u32,
}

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
    /// Its arrival rows when it is a whole line; a split tail has none.
    pub(crate) arrival: Option<u32>,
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

/// Why a scan stopped before the end of the held lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScanStop {
    /// The visitor returned `Break`.
    Visitor,
    /// The next line belongs to a record whose body must be loaded.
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
            arrival: 0,
            lines: 0,
            high: 0,
            cut: false,
            pending: None,
            clip: None,
            made: 0,
            windows: Vec::new(),
            cache: Cache::default(),
            spill: None,
            read: None,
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
        if !self.resolve_clip() {
            return;
        }
        self.push_line(Line::Rows(rows, arrival), number);
    }

    fn push_line(&mut self, line: Line<'_>, number: u64) -> bool {
        let Self {
            blocks,
            cache,
            width,
            made,
            high,
            rows,
            arrival,
            lines,
            ..
        } = self;
        let (line, bytes) = match line {
            Line::Stored { source, index, end } => match body::take(cache, source) {
                Ok(bytes) => (Line::Stored { source, index, end }, Some(bytes)),
                Err(_) => return false,
            },
            line => (line, None),
        };
        let width = *width;
        *high = (*high).max(number + 1);
        if !blocks.back().is_some_and(|block| block.takes(number)) {
            if let Some(last) = blocks.back_mut() {
                last.close();
            }
            blocks.push_back(Block::new(number, *made));
            *made += 1;
        }
        let block = blocks.back_mut().expect("a block takes the line");
        let (line_rows, line_arrival) = match line {
            Line::Rows(rows, arrival) => block.push_line(Input::Rows(rows, arrival), width),
            Line::Stored { source, index, end } => {
                let bytes = bytes.as_ref().expect("a stored line read its body");
                let view = bytes.view();
                let (line, shape) = source.line(&view, index);
                let palette = view.palette();
                let prefix = LinePrefix::new(shape, end);
                let arrival =
                    partial::capped_arrival(shape, line.layout, end, source.arrival(index));
                block.push_line(
                    Input::Stored {
                        line,
                        prefix,
                        palette,
                        arrival,
                    },
                    width,
                )
            }
            Line::Encoded(prefix) => block.push_line(Input::Encoded(prefix), width),
        };
        *rows += line_rows;
        *arrival += u64::from(line_arrival);
        *lines += 1;
        true
    }

    /// Drops `block`, forgetting its cached body when no owner of its record remains.
    fn discard(&mut self, block: Block) {
        if block.releases_record() {
            self.cache.forget(block.made);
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
        let (rows, arrival) = block.drop_front();
        self.rows -= rows;
        self.arrival -= u64::from(arrival);
        self.lines -= 1;
        self.cut = true;
        let emptied = block.front == block.end;
        if emptied {
            let block = self.blocks.pop_front().expect("the emptied block");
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
        (self.rows, self.arrival, self.lines) = (0, 0, 0);
        self.clip = None;
    }

    /// Takes the newest held line back, laid out at the store's width.
    pub(crate) fn pull(&mut self) -> Option<Pulled> {
        let newest = self.blocks.back()?;
        if !body::available(&self.cache, newest) {
            return None;
        }
        if !self.resolve_clip() {
            return None;
        }
        let width = self.width;
        let block = self.blocks.back_mut()?;
        let index = block.end.checked_sub(1)?;
        let rows = match line_rows(&mut self.cache, block, index, width) {
            Ok(rows) => rows,
            Err(_) => return None,
        };
        let number = block.number(index);
        let (removed_rows, arrival) = block.drop_back();
        let emptied = block.front == block.end;
        if emptied {
            let block = self.blocks.pop_back().expect("the emptied block");
            self.discard(block);
        }
        self.rows -= removed_rows;
        self.arrival -= u64::from(arrival);
        self.lines -= 1;
        Some(Pulled {
            number,
            rows,
            arrival: Some(arrival),
        })
    }

    /// Lays every held line out at `width` from now on: only their rows are
    /// counted again.
    pub(crate) fn set_width(&mut self, width: usize) {
        if width == self.width {
            return;
        }
        if !self.resolve_clip() {
            return;
        }
        if self
            .blocks
            .iter()
            .any(|block| block.has_units() && !body::available(&self.cache, block))
        {
            return;
        }
        self.width = width;
        self.rows = 0;
        for block in &mut self.blocks {
            let Some(rows) = block.recount(width, &mut self.cache) else {
                return;
            };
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
        let bytes = if !own && block.has_units() {
            body::peek(&self.cache, block).ok()
        } else {
            None
        };
        (block.front..block.end).map(move |index| {
            if own {
                return (index, block.rows(index));
            }
            let shape = block.shape(index);
            let end = clipped_end(self.clip, &self.blocks, block, index).unwrap_or(shape.cells());
            let view = bytes.as_ref().map(Unpacked::view);
            (index, count_line(shape, end, view.as_ref(), index, width))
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
            let (bytes, shapes) = match block.source() {
                Ok(source) => (cache.take(block.made, source), None),
                Err(need) => {
                    let Some((bytes, shapes)) = cache.resident(block.made) else {
                        return ControlFlow::Break(ScanStop::Need {
                            need,
                            from: LineNo(block.number(first)),
                            toward,
                        });
                    };
                    (Unpacked::Bytes(bytes), Some(shapes))
                }
            };
            let view = bytes.view();
            for index in indices {
                let (line, shape) = match shapes {
                    Some(shapes) => (view.line(index), shapes[index]),
                    None => block.line(&view, index),
                };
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
                for block in blocks.iter() {
                    let start = from.saturating_sub(block.base).max(block.front as u64);
                    if let ControlFlow::Break(stop) =
                        each(blocks, block, &mut (start as usize..block.end))
                    {
                        return ControlFlow::Break(stop);
                    }
                }
            }
            Toward::Older => {
                for block in blocks.iter().rev() {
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

    /// View `view` (the caller's number for it), `width` wide, shows held
    /// rows `rows` at that width (counted first: `count`): the blocks
    /// holding their lines are unpacked into the cache, and not handed out
    /// to be packed while the window stands. One window a view, whatever
    /// its width: it replaces the one the view showed before, and an empty
    /// range removes it, as `forget_view` does; the frame's close forgets
    /// them all (`forget_windows`).
    pub(crate) fn show(&mut self, view: u64, width: usize, rows: Range<u64>) {
        let end = rows.end.min(self.rows_at(width));
        if rows.start >= end {
            self.forget_view(view);
            return;
        }
        let (first_block, first_index, _) = self.locate(rows.start, width);
        let (last_block, last_index, _) = self.locate(end - 1, width);
        if self
            .blocks
            .range(first_block..=last_block)
            .any(|block| !body::available(&self.cache, block))
        {
            return;
        }
        let first = self.blocks[first_block].number(first_index);
        let last = self.blocks[last_block].number(last_index);
        {
            let Self { blocks, cache, .. } = self;
            for block in blocks.range(first_block..=last_block) {
                if body::take(cache, block).is_err() {
                    return;
                }
            }
        }
        self.forget_view(view);
        self.windows.push(Window { view, first, last });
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
        let windows = &*windows;
        blocks
            .iter_mut()
            .rev()
            .find_map(|block| block.pack_job(|block| shown(block, windows)))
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
        let visible = shown(block, windows);
        block.install(packed, visible);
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
                self.discard(block);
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
            self.keep_kept(block, kept, &cycle, &locate, &mut changed);
        }
        let mut next = pending.end;
        for (i, fate) in fates.iter().enumerate() {
            if *fate == Fate::New {
                let (at, index) = locate(i);
                let source = &cycle[at];
                let shape = source.shape(index);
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
    /// did not apply: a recorded block splits into its Same runs, while a
    /// plain block is written out line by line.
    fn keep_kept(
        &mut self,
        block: Block,
        kept: Vec<(usize, Kept)>,
        cycle: &VecDeque<Block>,
        locate: &impl Fn(usize) -> (usize, usize),
        changed: &mut Vec<LineNo>,
    ) {
        if block.has_record() {
            self.keep_recorded(block, kept, cycle, locate, changed);
            return;
        }
        for (offset, kept) in kept {
            let index = block.front + offset;
            let number = block.number(index);
            match kept {
                Kept::From(incoming) => {
                    self.keep_changed(number, incoming, cycle, locate, changed);
                }
                Kept::Same => {
                    let shape = block.shape(index);
                    self.push_stored(&block, index, number, shape.cells());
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
            if !matches!(kept_kind, Kept::Same) {
                at += 1;
                continue;
            }
            let start = front + offset;
            let mut end = start + 1;
            at += 1;
            while at < kept.len() {
                let (offset, kept_kind) = kept[at];
                if matches!(kept_kind, Kept::Same) && front + offset == end {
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
                Kept::Same => {
                    if fragments
                        .peek()
                        .is_some_and(|fragment| fragment.front == index)
                    {
                        let fragment = fragments.next().expect("the fragment is waiting");
                        self.adopt(fragment);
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
        let shape = source.shape(index);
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
    }

    /// Takes `block`, a pending one, back as the newest held block.
    fn adopt(&mut self, mut block: Block) {
        if let Some(last) = self.blocks.back_mut() {
            last.close();
        }
        let held = block.front..block.end;
        block.rows = held.clone().map(|index| u64::from(block.rows(index))).sum();
        self.rows += block.rows;
        self.arrival += held
            .map(|index| u64::from(block.arrival(index)))
            .sum::<u64>();
        self.lines += block.end - block.front;
        self.blocks.push_back(block);
    }

    /// The invariants the fuzzing checks: the sums agree with the lines,
    /// numbers rise, every block holds a line, no block holds more than a
    /// block's lines, and only the last is open.
    #[cfg(test)]
    pub(crate) fn check(&self) -> Result<(), String> {
        use super::block::tests::{index_owners, recorded_index_ptr};

        let (mut rows, mut arrival, mut lines) = (0, 0, 0);
        let mut next = None;
        for (at, block) in self.blocks.iter().enumerate() {
            block.check(at, at + 1 == self.blocks.len())?;
            if next.is_some_and(|next| block.number(block.front) < next) {
                return Err(format!("block {at}'s numbers go back"));
            }
            next = Some(block.end_number());
            let block_rows: u64 = (block.front..block.end)
                .map(|index| u64::from(block.rows(index)))
                .sum();
            if block_rows != block.rows {
                return Err(format!(
                    "block {at} counts {} rows of {block_rows}",
                    block.rows
                ));
            }
            rows += block_rows;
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
        if let Some(last) = self.blocks.back().map(|block| block.end_number() - 1) {
            if last >= self.high {
                return Err(format!("line {last} at or past high {}", self.high));
            }
        }
        if self.clip.is_some() && self.pending.is_some() {
            return Err("a deferred prefix stands while lines are pending".to_string());
        }
        if let Some(clip) = self.clip {
            let Clip { k, free } = clip;
            let last = self
                .blocks
                .back()
                .ok_or_else(|| "a deferred prefix stands without a held line".to_string())?;
            let index = last.end - 1;
            let shape = last.shape(index);
            if k == 0 || k >= shape.cells() {
                return Err(format!(
                    "the deferred prefix {k} is outside the {} cells of line {}",
                    shape.cells(),
                    last.number(index)
                ));
            }
            if shape.has_unit() {
                return Err(format!(
                    "the deferred prefix stands on unit line {}",
                    last.number(index)
                ));
            }
            let free_in_width = usize::try_from(free)
                .ok()
                .is_some_and(|free| free <= self.width);
            if free > k || !free_in_width {
                return Err(format!(
                    "the deferred prefix {k} has {free} free cells outside k and width {}",
                    self.width
                ));
            }
            let on_row = usize::try_from(k)
                .ok()
                .is_some_and(|k| self.width > 0 && k % self.width == 0);
            if !on_row {
                return Err(format!(
                    "the deferred prefix {k} is not on a row at width {}",
                    self.width
                ));
            }
            let rows = count_line(shape, k, None, index, self.width);
            if last.rows(index) != rows {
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

/// Line `index` of `block` laid out at `width`, its body read through the
/// cache.
fn line_rows(
    cache: &mut Cache,
    block: &Block,
    index: usize,
    width: usize,
) -> Result<Vec<Row>, Need> {
    let bytes = body::take(cache, block)?;
    let view = bytes.view();
    let mut rows = Vec::new();
    let (line, shape) = block.line(&view, index);
    layout(
        line,
        LinePrefix::all(shape),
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
    /// `Ok(None)` past the last and `Err(Need)` when its body is missing.
    pub(crate) fn next_line(
        &mut self,
        rows: &mut Vec<Row>,
        starts: &mut Vec<u32>,
    ) -> Result<Option<(u64, u32)>, Need> {
        let store = self.store;
        let Some(block) = store.blocks.get(self.at) else {
            return Ok(None);
        };
        if self.bytes.is_none() {
            self.bytes = Some(body::peek(&store.cache, block)?);
        }
        let view = self
            .bytes
            .as_ref()
            .expect("the block's body is cached")
            .view();
        let (index, skip) = (self.index, std::mem::take(&mut self.skip));
        let (line, shape) = block.line(&view, index);
        let end = clipped_end(store.clip, &store.blocks, block, index).unwrap_or(shape.cells());
        layout(
            line,
            LinePrefix::new(shape, end),
            view.palette(),
            self.width,
            skip,
            rows,
            starts,
        );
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
        Ok(Some((block.number(index), skip)))
    }
}

#[cfg(test)]
mod scan_protected_tests;
#[cfg(test)]
mod tests;
