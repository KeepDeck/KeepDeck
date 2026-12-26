//! Exact row reads, counts and view windows over the held blocks.

use std::num::NonZeroUsize;
use std::ops::{Range, RangeInclusive};

use super::super::block::{count_line, Block, Counted};
use super::super::line::{
    layout_until, row_holding, row_holding_simple, rows_at, LinePrefix, Links, Shape,
};
use super::super::pack::Unpacked;
use super::{body, clipped_end, LineStore, Need, Seek, SeekFrom, SeekResult, Toward, Window};
use crate::{LineNo, Row, RowId};

/// A row in one held fragment, or the offset left after passing it.
enum FragmentRow {
    At {
        index: usize,
        sub: u32,
        rows: u32,
        unused: u64,
    },
    Past { remaining: u64 },
}

/// Entering from the newer side starts at the last sub-row, using the
/// same clamp as an explicit row whose sub-row exceeds the line's height.
fn entry(block: &Block, toward: Toward) -> RowId {
    match toward {
        Toward::Newer => RowId {
            line: LineNo(block.number(block.front)),
            sub: 0,
        },
        Toward::Older => RowId {
            line: LineNo(block.end_number() - 1),
            sub: u32::MAX,
        },
    }
}

fn clamp_sub(sub: u32, rows: u32) -> u32 {
    sub.min(rows - 1)
}

/// The rows of one block's held lines at one width.
pub(super) struct LinesAt<'a> {
    store: &'a LineStore,
    block: &'a Block,
    width: usize,
    /// The block is laid out at `width`: its lines' rows are read off it.
    own: bool,
    simple_max: Option<u32>,
    shapes: Option<&'a [Shape]>,
    bytes: Option<Unpacked<'a>>,
    next: usize,
    end: usize,
}

impl Iterator for LinesAt<'_> {
    type Item = (usize, u32);

    fn next(&mut self) -> Option<Self::Item> {
        let index = self.next;
        if index >= self.end {
            return None;
        }
        self.next += 1;
        Some((index, self.line_rows(index)))
    }
}

impl LinesAt<'_> {
    /// The rows above row `sub` of line `line`, an oversized sub-row
    /// clamped to the line's last.
    pub(super) fn offset(self, line: usize, sub: u32) -> Option<u64> {
        let mut above = 0;
        for (index, rows) in self {
            if index == line {
                return Some(above + u64::from(clamp_sub(sub, rows)));
            }
            above += u64::from(rows);
        }
        None
    }

    fn line_rows(&self, index: usize) -> u32 {
        if let Some(max_cells) = self.simple_max {
            if self.width >= max_cells as usize {
                return 1;
            }
            let shapes = self
                .shapes
                .expect("simple width below max_cells read its resident forms");
            let shape = shapes[index];
            let end =
                clipped_end(self.store.clip, &self.store.blocks, self.block, index)
                    .unwrap_or(shape.cells());
            return count_line(shape, end, None, index, self.width);
        }
        if self.own {
            return self.block.rows(index);
        }
        let shape = self.block.shape(index);
        let end =
            clipped_end(self.store.clip, &self.store.blocks, self.block, index)
                .unwrap_or(shape.cells());
        let view = self.bytes.as_ref().map(Unpacked::view);
        count_line(shape, end, view.as_ref(), index, self.width)
    }
}

fn geometry_need(block: &Block) -> Need {
    Need::geometry(
        block
            .recorded_reserve()
            .expect("simple geometry belongs to a recorded block"),
    )
}

impl LineStore {
    /// The exact geometry needed before the trimmed head's deferred rows
    /// become exact.
    pub(super) fn trimmed_need(&self) -> Option<Need> {
        let trimmed = self.trimmed.as_ref()?;
        let head = self
            .blocks
            .front()
            .expect("a trimmed head remains held");
        debug_assert_eq!(head.made, trimmed.made, "trimmed rows belong to the head");
        Some(geometry_need(head))
    }

    /// The held lines' rows at `width`: kept at the store's width while
    /// every block is laid out at it, and otherwise as the blocks are counted
    /// (`count`). While the head's trimmed rows are unresolved, the width it
    /// is laid out at has no exact height to report.
    pub(crate) fn rows_at(&self, width: usize) -> Result<u64, Need> {
        if width == self.width && self.stale == 0 {
            if let Some(need) = self.trimmed_need() {
                return Err(need);
            }
            return Ok(self.rows);
        }
        let mut rows = 0;
        for at in 0..self.blocks.len() {
            rows += self.block_rows(at, width)?;
        }
        Ok(rows)
    }

    /// How many rows, up to `want`, the newest held lines can be taken back
    /// for at the store's width with what memory holds: the blocks are passed
    /// from the newest, no more of them than that takes, until one whose body
    /// is not in memory.
    pub(crate) fn tail_rows(&self, want: usize) -> usize {
        let mut rows = 0;
        for at in (0..self.blocks.len()).rev() {
            if rows >= want || !body::available(&self.cache, &self.blocks[at]) {
                break;
            }
            let Ok(more) = self.block_rows(at, self.width) else {
                break;
            };
            rows = rows.saturating_add(usize::try_from(more).unwrap_or(usize::MAX));
        }
        rows.min(want)
    }

    /// Counts the held lines' rows at `width`, a block at a time — at the
    /// store's, laying the blocks that are not yet out at it — only the
    /// blocks not laid out at it whose lines changed since they were last
    /// counted at it: growth, eviction and a line taken back change them. A
    /// block keeps the count of one other width. Bodies are read around the
    /// cache, so a count never pushes out the bodies a view shows. A block's
    /// count is kept only after all its lines are counted, and stays when a
    /// later block's record is missing.
    pub(crate) fn count(&mut self, width: usize) -> Result<(), Need> {
        if width == self.width && self.stale == 0 {
            return Ok(());
        }
        for at in 0..self.blocks.len() {
            let awaits = width == self.width && self.blocks[at].laid != width;
            if awaits && self.lay(at).is_ok() {
                continue;
            }
            let block = &self.blocks[at];
            if self.exact_height(at, block, width).is_some() {
                continue;
            }
            let rows = self.count_block(block, width)?;
            let shift = self.stale_shift_at(at);
            let block = &mut self.blocks[at];
            block.other = Some(Counted {
                width,
                front: block.front,
                end: block.end,
                rows,
            });
            self.stale_shift += self.stale_shift_at(at) - shift;
        }
        Ok(())
    }

    /// Sums `block`'s held rows at `width`, reading its body only when it
    /// holds a unit, and the forms kept for it when a Simple record is
    /// narrower than its `max_cells`.
    pub(super) fn count_block(&self, block: &Block, width: usize) -> Result<u64, Need> {
        self.count_to(block, block.end, width)
    }

    /// The same for its held lines before index `end` alone.
    pub(super) fn count_to(&self, block: &Block, end: usize, width: usize) -> Result<u64, Need> {
        let mut lines = self.lines_at(block, width)?;
        lines.end = lines.end.min(end);
        Ok(lines.map(|(_, rows)| u64::from(rows)).sum())
    }

    /// The rows `count_to` gives, and those of them above the row that holds
    /// cell `cell` of line `index`, one of the lines counted: the lines are
    /// passed once, and the body read at most once.
    pub(super) fn count_around(
        &self,
        block: &Block,
        end: usize,
        (index, cell): (usize, u32),
        width: usize,
    ) -> Result<(u64, u64), Need> {
        let mut lines = self.lines_at(block, width)?;
        let (sub, _) = self.holding_in(block, index, cell, width, lines.bytes.as_ref())?;
        lines.end = lines.end.min(end);
        let (mut rows, mut above) = (0, u64::from(sub));
        for (at, count) in lines {
            if at < index {
                above += u64::from(count);
            }
            rows += u64::from(count);
        }
        Ok((rows, above))
    }

    /// The rows at `width` of held block `at`: known without a walk, or its
    /// lines counted, the forms or the body read around the cache only when
    /// their layout takes them.
    fn block_rows(&self, at: usize, width: usize) -> Result<u64, Need> {
        let block = &self.blocks[at];
        match self.exact_height(at, block, width) {
            Some(rows) => Ok(rows),
            None => self.count_block(block, width),
        }
    }

    /// `block`'s held lines, each with its rows at `width`: the headers'
    /// at the block's width; at another laid out from the header, and from
    /// the body — read once, around the cache — for a line with a unit.
    /// Simple geometry uses one row at `width >= max_cells`, and otherwise
    /// the forms kept for its original line indices. The cache keeps its order.
    pub(super) fn lines_at<'a>(
        &'a self,
        block: &'a Block,
        width: usize,
    ) -> Result<LinesAt<'a>, Need> {
        self.lines_from(
            block,
            width,
            || {
                self.cache
                    .peek_shapes(block.made)
                    .ok_or_else(|| geometry_need(block))
            },
            || body::peek(&self.cache, block),
        )
    }

    /// The same lines when memory already holds all that their rows take,
    /// unpacked. The cache keeps its order.
    pub(super) fn lines_held<'a>(
        &'a self,
        block: &'a Block,
        width: usize,
    ) -> Option<LinesAt<'a>> {
        self.lines_from(
            block,
            width,
            || self.cache.peek_shapes(block.made).ok_or(()),
            || body::held(&self.cache, block).ok_or(()),
        )
        .ok()
    }

    /// `block`'s lines at `width`, its forms or its body asked for only
    /// when their rows take them.
    fn lines_from<'a, E>(
        &'a self,
        block: &'a Block,
        width: usize,
        forms: impl FnOnce() -> Result<&'a [Shape], E>,
        body: impl FnOnce() -> Result<Unpacked<'a>, E>,
    ) -> Result<LinesAt<'a>, E> {
        let own = width == block.laid;
        let simple_max = block.simple_max_cells();
        let mut shapes = None;
        let mut bytes = None;
        if let Some(max_cells) = simple_max {
            if width < max_cells as usize {
                shapes = Some(forms()?);
            }
        } else if !own && block.has_units() {
            bytes = Some(body()?);
        }
        Ok(LinesAt {
            store: self,
            block,
            width,
            own,
            simple_max,
            shapes,
            bytes,
            next: block.front,
            end: block.end,
        })
    }

    /// Walk from a held row of fragment `at`. Crossing its last row spends
    /// one step to enter the next fragment, unless the store ends here.
    fn locate_in(
        &self,
        at: usize,
        from: RowId,
        width: usize,
        toward: Toward,
        mut distance: u64,
        clamp: bool,
    ) -> Result<FragmentRow, Need> {
        let block = &self.blocks[at];
        let start = entry(block, toward);
        if !clamp && from == start {
            if let Some(rows) = self.exact_height(at, block, width) {
                if distance >= rows {
                    return Ok(FragmentRow::Past {
                        remaining: distance - rows,
                    });
                }
            }
        }
        let lines = self.lines_at(block, width)?;
        let mut index = (from.line.0 - block.base) as usize;
        let mut sub = from.sub;
        loop {
            let rows = lines.line_rows(index);
            sub = clamp_sub(sub, rows);
            let (available, boundary) = match toward {
                Toward::Newer => (rows - 1 - sub, index + 1 == block.end),
                Toward::Older => (sub, index == block.front),
            };
            let travel = distance.min(u64::from(available)) as u32;
            distance -= u64::from(travel);
            if distance == 0 || (boundary && clamp) {
                let sub = match toward {
                    Toward::Newer => sub + travel,
                    Toward::Older => sub - travel,
                };
                return Ok(FragmentRow::At {
                    index,
                    sub,
                    rows,
                    unused: distance,
                });
            }
            distance -= 1;
            if boundary {
                return Ok(FragmentRow::Past {
                    remaining: distance,
                });
            }
            sub = start.sub;
            match toward {
                Toward::Newer => index += 1,
                Toward::Older => index -= 1,
            }
        }
    }

    /// Offset in the held fragment, clamping an oversized sub-row to the
    /// line's last row. A line outside the fragment needs no geometry.
    pub(super) fn offset_in(
        &self,
        block: &Block,
        id: RowId,
        width: usize,
    ) -> Result<Option<u64>, Need> {
        if !(block.number(block.front)..block.end_number()).contains(&id.line.0) {
            return Ok(None);
        }
        let index = (id.line.0 - block.base) as usize;
        Ok(self.lines_at(block, width)?.offset(index, id.sub))
    }

    /// Move by signed rows, positive toward newer lines. Retry a miss with
    /// its returned seek: the line number survives eviction of older blocks.
    pub(crate) fn seek(&self, mut seek: Seek) -> SeekResult {
        let (mut at, mut from) = match seek.from {
            SeekFrom::First => {
                let Some(block) = self.blocks.front() else {
                    return SeekResult::Empty;
                };
                (0, entry(block, Toward::Newer))
            }
            SeekFrom::Last => {
                let Some(block) = self.blocks.back() else {
                    return SeekResult::Empty;
                };
                (self.blocks.len() - 1, entry(block, Toward::Older))
            }
            SeekFrom::Row(id) => {
                let Some(at) = self.holding(id.line.0) else {
                    return SeekResult::Lost;
                };
                (at, id)
            }
        };
        let toward = if seek.by < 0 {
            Toward::Older
        } else {
            Toward::Newer
        };
        loop {
            let first = at == 0;
            let last = at + 1 == self.blocks.len();
            let clamp = match toward {
                Toward::Older => first,
                Toward::Newer => last,
            };
            match self.locate_in(at, from, seek.width, toward, seek.remaining, clamp) {
                Err(need) => {
                    seek.from = SeekFrom::Row(from);
                    return SeekResult::Need { need, resume: seek };
                }
                Ok(FragmentRow::Past { remaining }) => {
                    seek.remaining = remaining;
                    at = match toward {
                        Toward::Older => at - 1,
                        Toward::Newer => at + 1,
                    };
                    from = entry(&self.blocks[at], toward);
                }
                Ok(FragmentRow::At {
                    index,
                    sub,
                    rows,
                    unused,
                }) => {
                    let block = &self.blocks[at];
                    return SeekResult::Reached {
                        position: RowId {
                            line: LineNo(block.number(index)),
                            sub,
                        },
                        moved: seek.moved(unused),
                        first: first && index == block.front && sub == 0,
                        last: last && index + 1 == block.end && sub + 1 == rows,
                    };
                }
            }
        }
    }

    /// The block and line holding held row `row` at `width` (below
    /// `rows_at(width)`), and the row's place in its line.
    fn locate(&self, mut row: u64, width: usize) -> Result<(usize, usize, u32), Need> {
        for (at, block) in self.blocks.iter().enumerate() {
            let first = entry(block, Toward::Newer);
            match self.locate_in(at, first, width, Toward::Newer, row, false)? {
                FragmentRow::At { index, sub, .. } => return Ok((at, index, sub)),
                FragmentRow::Past { remaining } => row = remaining,
            }
        }
        panic!("held row past the store's rows")
    }

    /// The held rows at `width` from `start` on, a line at a time: each
    /// line's number, its rows from the first asked and their first cells'
    /// offsets.
    pub(crate) fn rows_from(&self, start: u64, width: usize) -> Result<StoredRows<'_>, Need> {
        let total = self.rows_at(width)?;
        let (at, index, skip) = if start < total {
            self.locate(start, width)?
        } else {
            (self.blocks.len(), 0, 0)
        };
        Ok(StoredRows {
            store: self,
            width,
            at,
            index,
            skip,
            links: Links::Full,
            by_id: false,
            read: None,
        })
    }

    /// Begin on this held line without counting its predecessors. The
    /// first body read supplies the shape for clamping the requested sub.
    pub(crate) fn display_from(&self, top: RowId, width: usize) -> Option<StoredRows<'_>> {
        self.walk_from(top, width, Links::Presence)
    }

    /// As [`display_from`](Self::display_from), with the links whole whose
    /// addresses take no more than `longest` bytes.
    pub(crate) fn full_from(
        &self,
        top: RowId,
        width: usize,
        longest: usize,
    ) -> Option<StoredRows<'_>> {
        self.walk_from(top, width, Links::Within(longest))
    }

    fn walk_from(&self, top: RowId, width: usize, links: Links) -> Option<StoredRows<'_>> {
        let at = self.holding(top.line.0)?;
        Some(StoredRows {
            store: self,
            width,
            at,
            index: (top.line.0 - self.blocks[at].base) as usize,
            skip: top.sub,
            links,
            by_id: true,
            read: None,
        })
    }

    /// The row of held line `line` at `width` that holds its cell `cell` —
    /// its last for a cell past its end — and the offset of that row's first
    /// cell; none for a line not held. Only that line is looked at, and its
    /// record is needed only when what memory holds cannot tell the row.
    pub(crate) fn row_holding(
        &self,
        line: LineNo,
        cell: u32,
        width: usize,
    ) -> Result<Option<(RowId, u32)>, Need> {
        let Some(at) = self.holding(line.0) else {
            return Ok(None);
        };
        let block = &self.blocks[at];
        let index = (line.0 - block.base) as usize;
        let (sub, start) = self.holding_in(block, index, cell, width, None)?;
        Ok(Some((RowId { line, sub }, start)))
    }

    /// The record with the first body that cannot be read from line `line` on
    /// `toward` older or newer lines. Only two blocks are looked at: the one
    /// holding `line`, or for a line not held the nearest that way, and, with
    /// at most `near` lines left in it that way, `line` among them, the one
    /// after it. Nothing is read, unpacked or counted, and the cache keeps
    /// its order.
    pub(crate) fn missing_ahead(&self, line: LineNo, toward: Toward, near: usize) -> Option<Need> {
        let (at, left) = match toward {
            Toward::Older => {
                let past = self
                    .blocks
                    .partition_point(|block| block.number(block.front) <= line.0);
                let at = past.checked_sub(1)?;
                let block = &self.blocks[at];
                let end = block.end_number().min(line.0.saturating_add(1));
                (at, end - block.number(block.front))
            }
            Toward::Newer => {
                let at = self
                    .blocks
                    .partition_point(|block| block.end_number() <= line.0);
                let block = self.blocks.get(at)?;
                let from = block.number(block.front).max(line.0);
                (at, block.end_number() - from)
            }
        };
        if let Some(need) = body::missing(&self.cache, &self.blocks[at]) {
            return Some(need);
        }
        if left > near as u64 {
            return None;
        }
        let next = match toward {
            Toward::Older => at.checked_sub(1)?,
            Toward::Newer => at + 1,
        };
        body::missing(&self.cache, self.blocks.get(next)?)
    }

    /// The same within line `index` of `block`, whose body is `read` if the
    /// caller has it.
    fn holding_in(
        &self,
        block: &Block,
        index: usize,
        cell: u32,
        width: usize,
        read: Option<&Unpacked<'_>>,
    ) -> Result<(u32, u32), Need> {
        const FIRST: (u32, u32) = (0, 0);
        let on_first = cell == 0
            || match block.simple_max_cells() {
                // Without a unit, a row breaks only once it is full.
                Some(max_cells) => (cell as usize) < width || max_cells as usize <= width,
                None => width == block.laid && block.rows(index) == 1,
            };
        if on_first {
            return Ok(FIRST);
        }
        let prefix = self.prefix(block, index)?;
        if prefix.fits(width) {
            return Ok(FIRST);
        }
        if !prefix.has_unit() {
            return Ok(row_holding_simple(prefix, cell, width));
        }
        let peeked;
        let bytes = match read {
            Some(bytes) => bytes,
            None => {
                peeked = body::peek(&self.cache, block)?;
                &peeked
            }
        };
        let line = bytes.view().line(index);
        Ok(row_holding(line, prefix, cell, width))
    }

    /// Line `index` of `block` up to the boundary it is read to, or the
    /// geometry missing to tell its shape.
    pub(super) fn prefix(&self, block: &Block, index: usize) -> Result<LinePrefix, Need> {
        let shape = if block.simple_max_cells().is_some() {
            let shapes = self.cache.peek_shapes(block.made);
            shapes.ok_or_else(|| geometry_need(block))?[index]
        } else {
            block.shape(index)
        };
        let end = clipped_end(self.clip, &self.blocks, block, index).unwrap_or(shape.cells());
        Ok(LinePrefix::new(shape, end))
    }

    /// The index among the held rows at `width` of row `sub` of line
    /// `line` (its last row past them); the next held line's first row for
    /// a line not held, and `rows_at(width)` past the last.
    pub(crate) fn index_of(&self, line: u64, sub: u32, width: usize) -> Result<u64, Need> {
        let id = RowId {
            line: LineNo(line),
            sub,
        };
        let mut before = 0;
        for (at, block) in self.blocks.iter().enumerate() {
            // A gap belongs to the first row of the next held line.
            let first = entry(block, Toward::Newer);
            if let Some(offset) = self.offset_in(block, id.max(first), width)? {
                return Ok(before + offset);
            }
            before += self.block_rows(at, width)?;
        }
        Ok(before)
    }

    /// Held line numbers strictly after `first`, or none if it was lost.
    /// Fragment boundaries can skip numbers, including within one record.
    pub(crate) fn lines_after(&self, first: LineNo) -> Option<impl Iterator<Item = LineNo> + '_> {
        let at = self.holding(first.0)?;
        let rest = first.0 + 1..self.blocks[at].end_number();
        let later = self
            .blocks
            .range(at + 1..)
            .flat_map(|block| block.number(block.front)..block.end_number());
        Some(rest.chain(later).map(LineNo))
    }

    /// Replace the window only after its whole range has been established.
    pub(crate) fn replace_window(&mut self, view: u64, lines: Option<RangeInclusive<LineNo>>) {
        self.forget_view(view);
        if let Some(lines) = lines {
            self.windows.push(Window {
                view,
                first: lines.start().0,
                last: lines.end().0,
            });
        }
    }

    /// The bodies cached for the lines in `view`'s window become the most
    /// recently used: a record read for a line past them takes the place of
    /// another first. Nothing is read or unpacked for it.
    pub(crate) fn touch_window(&mut self, view: u64) {
        let Some(&Window { first, last, .. }) =
            self.windows.iter().find(|window| window.view == view)
        else {
            return;
        };
        let at = self
            .blocks
            .partition_point(|block| block.end_number() <= first);
        for block in self.blocks.range(at..) {
            if block.number(block.front) > last {
                break;
            }
            self.cache.touch(block.made);
        }
    }

    /// View `view` (the caller's number for it), `width` wide, shows held
    /// rows `rows` at that width (counted first: `count`): the blocks
    /// holding their lines are unpacked into the cache, and not handed out
    /// to be packed while the window stands. One window a view, whatever
    /// its width: it replaces the one the view showed before, and an empty
    /// range removes it, as `forget_view` does; the frame's close forgets
    /// them all (`forget_windows`). A missing body leaves the view's old
    /// window in place.
    pub(crate) fn show(&mut self, view: u64, width: usize, rows: Range<u64>) -> Result<(), Need> {
        if rows.start >= rows.end {
            self.forget_view(view);
            return Ok(());
        }
        let end = rows.end.min(self.rows_at(width)?);
        if rows.start >= end {
            self.forget_view(view);
            return Ok(());
        }
        let (first_block, first_index, _) = self.locate(rows.start, width)?;
        let (last_block, last_index, _) = self.locate(end - 1, width)?;
        for block in self.blocks.range(first_block..=last_block) {
            if let Some(need) = body::missing(&self.cache, block) {
                return Err(need);
            }
        }
        let first = self.blocks[first_block].number(first_index);
        let last = self.blocks[last_block].number(last_index);
        {
            let Self { blocks, cache, .. } = self;
            for block in blocks.range(first_block..=last_block) {
                body::take(cache, block)?;
            }
        }
        self.replace_window(view, Some(LineNo(first)..=LineNo(last)));
        Ok(())
    }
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
    links: Links,
    /// It began at a row named by its id, so the line may have fewer rows
    /// than `skip`: its last is read then.
    by_id: bool,
    /// Block `at`'s body and forms, once its first line is read: a packed
    /// body the cache does not hold is unpacked once for the walk.
    read: Option<body::BlockRead<'a>>,
}

/// What was laid out of one line.
pub(crate) struct LineRows {
    /// The line's number.
    line: u64,
    /// The first of its rows laid out.
    sub: u32,
    /// The line's cell offset of the row after them; none when they reach
    /// its end.
    next: Option<u32>,
}

impl StoredRows<'_> {
    /// Emit only the requested rows, each with the line's cell offsets of
    /// its first cell and of the row after it in the same line, whether that
    /// one is requested or not. A limit or a miss leaves the cursor on the
    /// first unconsumed row, including across gaps in line numbers.
    pub(crate) fn visit_within(
        &mut self,
        mut limit: usize,
        mut emit: impl FnMut(RowId, u32, Option<u32>, Row),
    ) -> Result<Option<RowId>, (Need, RowId)> {
        let (mut rows, mut starts) = (Vec::new(), Vec::new());
        while let Some(block) = self.store.blocks.get(self.at) {
            let next = RowId {
                line: LineNo(block.number(self.index)),
                sub: self.skip,
            };
            let Some(most) = NonZeroUsize::new(limit) else {
                return Ok(Some(next));
            };
            let Some(laid) = self
                .next_line_within(&mut rows, &mut starts, most)
                .map_err(|need| (need, next))?
            else {
                break;
            };
            limit -= rows.len();
            let ends = starts.iter().skip(1).copied().map(Some);
            let ends = starts.iter().copied().zip(ends.chain([laid.next]));
            for (sub, (row, (start, end))) in (laid.sub..).zip(rows.drain(..).zip(ends)) {
                let id = RowId {
                    line: LineNo(laid.line),
                    sub,
                };
                emit(id, start, end, row);
            }
            starts.clear();
        }
        Ok(None)
    }

    /// The next line's number, its rows from the first asked, and each row's
    /// first cell's offset in the line, appended to `rows` and `starts`;
    /// `Ok(None)` past the last and `Err(Need)` when its body is missing.
    #[cfg(test)]
    pub(crate) fn next_line(
        &mut self,
        rows: &mut Vec<Row>,
        starts: &mut Vec<u32>,
    ) -> Result<Option<(u64, u32)>, Need> {
        let laid = self.next_line_within(rows, starts, NonZeroUsize::MAX)?;
        Ok(laid.map(|laid| (laid.line, laid.sub)))
    }

    /// Reads at most `limit` rows of the next line, so a range read does not
    /// build the rest of a long line. When the line ends within `limit` rows
    /// the walk advances; otherwise `skip` advances by the rows built and a
    /// later call continues the same line.
    pub(crate) fn next_line_within(
        &mut self,
        rows: &mut Vec<Row>,
        starts: &mut Vec<u32>,
        limit: NonZeroUsize,
    ) -> Result<Option<LineRows>, Need> {
        let store = self.store;
        let Some(block) = store.blocks.get(self.at) else {
            return Ok(None);
        };
        if self.read.is_none() {
            self.read = Some(body::peek_block(&store.cache, block)?);
        }
        let source = self.read.as_ref().expect("the block's body is read");
        let view = source.bytes.view();
        let index = self.index;
        let (line, shape) = body::line(block, &view, source.shapes, index);
        let end = clipped_end(store.clip, &store.blocks, block, index).unwrap_or(shape.cells());
        let prefix = LinePrefix::new(shape, end);
        let skip = if self.skip != 0 && self.by_id {
            clamp_sub(self.skip, rows_at(prefix, line.layout, self.width))
        } else {
            self.skip
        };
        let before = rows.len();
        let next = layout_until(
            line,
            prefix,
            view.palette(),
            self.links,
            self.width,
            skip,
            Some(limit),
            rows,
            starts,
        );
        if next.is_none() {
            self.skip = 0;
            self.index += 1;
            if self.index >= block.end {
                self.read = None;
                self.at += 1;
                self.index = self
                    .store
                    .blocks
                    .get(self.at)
                    .map_or(0, |block| block.front);
            }
        } else {
            let produced = rows.len() - before;
            self.skip = skip
                .checked_add(u32::try_from(produced).expect("a line's rows fit in u32"))
                .expect("the next row fits in u32");
        }
        Ok(Some(LineRows {
            line: block.number(index),
            sub: skip,
            next,
        }))
    }
}
