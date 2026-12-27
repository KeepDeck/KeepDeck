//! xterm's reflow, ported literally: `Buffer._reflowLarger`,
//! `_reflowLargerAdjustViewport` and `_reflowSmaller`
//! (`common/buffer/Buffer.ts:300-512`) and the helpers of
//! `common/buffer/BufferReflow.ts`. The logical line holding the cursor is
//! never rewrapped; xterm's viewport (`ydisp`) has no counterpart here.

use std::mem;

use super::Screen;
use crate::lines::wrapped_len;
use crate::{Cell, Row};

/// The rows a wider reflow removed, and how many were past the rows the
/// ring had above the screen.
#[derive(Default)]
pub(super) struct Larger {
    pub(super) removed: usize,
    pub(super) need: usize,
}

impl Screen {
    /// Rewraps the held lines from `old_cols` to `cols` columns; the height
    /// is already `rows`, the lines still `old_cols` wide when narrowing.
    /// `saved`, the saved cursor's ring index, moves with the rows when
    /// narrowing. A widening reports the rows removed and the shortage past
    /// the rows above the screen; its caller pulls that shortage and adjusts
    /// `saved` after the front-added rows.
    pub(super) fn reflow(
        &mut self,
        old_cols: usize,
        cols: usize,
        rows: usize,
        saved: &mut usize,
    ) -> Larger {
        if cols > old_cols {
            self.reflow_larger(old_cols, cols)
        } else if cols < old_cols {
            self.reflow_smaller(old_cols, cols, rows, saved);
            Larger::default()
        } else {
            Larger::default()
        }
    }

    /// `_reflowLarger`: wrapped lines rejoin and the rows they no longer need
    /// go. Returns the rows removed and how many were past the ring's rows
    /// above the screen.
    fn reflow_larger(&mut self, old_cols: usize, cols: usize) -> Larger {
        let ybase = self.history();
        let cursor = ybase + self.y;
        let to_remove = self.lines_to_remove(old_cols, cols, cursor);
        let mut removed = 0;
        for &(start, count) in to_remove.iter().rev() {
            self.ring.lines.drain(start..start + count);
            removed += count;
        }
        Larger {
            removed,
            need: removed.saturating_sub(ybase),
        }
    }

    /// `reflowLargerGetLinesToRemove`: rejoins every wrapped line but the
    /// cursor's in place and lists the rows left over, as `(start, count)`.
    fn lines_to_remove(
        &mut self,
        old_cols: usize,
        cols: usize,
        cursor: usize,
    ) -> Vec<(usize, usize)> {
        let null = Cell::default();
        let lines = &mut self.ring.lines;
        let mut to_remove = Vec::new();
        let mut y = 0;
        while y + 1 < lines.len() {
            if !lines[y + 1].wrapped() {
                y += 1;
                continue;
            }
            let mut end = y + 1;
            while end < lines.len() && lines[end].wrapped() {
                end += 1;
            }
            if (y..end).contains(&cursor) {
                y = end;
                continue;
            }
            let mut group: Vec<Row> = (y..end).map(|i| mem::take(&mut lines[i])).collect();
            let filled = group[group.len() - 1].filled();
            let mut dest_line = 0;
            let mut dest_col = wrapped_len(&group, 0, old_cols);
            let mut src_line = 1;
            let mut src_col = 0;
            while src_line < group.len() {
                let src_len = wrapped_len(&group, src_line, old_cols);
                let count = (src_len - src_col).min(cols - dest_col);
                copy_cells(
                    &mut group,
                    Place {
                        row: src_line,
                        col: src_col,
                    },
                    Place {
                        row: dest_line,
                        col: dest_col,
                    },
                    count,
                );
                dest_col += count;
                if dest_col == cols {
                    dest_line += 1;
                    dest_col = 0;
                }
                src_col += count;
                if src_col == src_len {
                    src_line += 1;
                    src_col = 0;
                }
                // A wide character that no longer fits the end moves to the
                // next row, leaving an empty cell.
                if dest_col == 0
                    && dest_line != 0
                    && group[dest_line - 1].cells()[cols - 1].width() == 2
                {
                    let last = Place {
                        row: dest_line - 1,
                        col: cols - 1,
                    };
                    let start = Place {
                        row: dest_line,
                        col: 0,
                    };
                    copy_cells(&mut group, last, start, 1);
                    dest_col += 1;
                    group[dest_line - 1].cells_mut()[cols - 1] = null.clone();
                }
            }
            group[dest_line].replace_cells(dest_col, cols, &null, false);
            let count = (1..group.len())
                .rev()
                .take_while(|&i| i > dest_line || group[i].trimmed_len() == 0)
                .count();
            let len = group.len();
            group[len - count - 1].keep_filled(filled);
            for (i, row) in group.into_iter().enumerate() {
                lines[y + i] = row;
            }
            if count > 0 {
                to_remove.push((y + len - count, count));
            }
            y = end;
        }
        to_remove
    }

    /// `_reflowSmaller`: long lines rewrap into more rows, the new ones
    /// inserted after their line; the history absorbs them while the cursor
    /// keeps its row.
    fn reflow_smaller(&mut self, old_cols: usize, cols: usize, rows: usize, saved: &mut usize) {
        let null = Cell::default();
        let max = self.ring_limit() + rows;
        let beyond = self.store.as_ref().is_some_and(|store| store.lines() > 0);
        let mut ybase = self.history();
        let mut to_insert: Vec<(usize, Vec<Row>)> = Vec::new();
        let mut count_to_insert = 0;
        let mut y = self.ring.lines.len() as isize - 1;
        // `lines.length`: xterm's `pop` only lowers it, and the pass goes on
        // reading the rows past it by index (`CircularList.get` checks no
        // bounds); they leave at the end.
        let mut kept = self.ring.lines.len();
        while y >= 0 {
            let last = y as usize;
            let line = &self.ring.lines[last];
            if !line.wrapped() && line.trimmed_len() <= cols {
                y -= 1;
                continue;
            }
            let mut first = last;
            while self.ring.lines[first].wrapped() && first > 0 {
                first -= 1;
            }
            y = first as isize;
            let len = last + 1 - first;
            let cursor = ybase + self.y;
            if (first..first + len).contains(&cursor) {
                y -= 1;
                continue;
            }
            let mut group: Vec<Row> = (first..first + len)
                .map(|i| mem::take(&mut self.ring.lines[i]))
                .collect();
            // xterm copies in place, backwards: its rows give at least
            // `cols` cells, so a cell never moves left of where it was read.
            // A row a wider cluster wrapped from gives fewer, so the cells
            // are read from the rows as they were.
            let source = group.clone();
            let last_len = source[len - 1].trimmed_len();
            let lengths = new_line_lengths(&source, old_cols, cols);
            let lines_to_add = lengths.len() as isize - len as isize;
            let held = kept as isize;
            let trimmed = if ybase == 0 && !beyond && self.y as isize != held - 1 {
                (self.y as isize - max as isize + lines_to_add).max(0)
            } else {
                (held - max as isize + lines_to_add).max(0)
            };
            let added = lines_to_add.max(0) as usize;
            group.extend((0..added).map(|_| Row::new(old_cols, &null, true)));

            // Copy backwards, in place.
            let mut dest_line = lengths.len() as isize - 1;
            let mut dest_col = length_at(&lengths, dest_line);
            if dest_col == 0 && dest_line >= 0 {
                dest_line -= 1;
                dest_col = length_at(&lengths, dest_line);
            }
            let mut src_line = group.len() as isize - lines_to_add - 1;
            let mut src_col = last_len;
            while src_line >= 0 {
                let count = src_col.min(dest_col);
                if dest_line < 0 || src_line as usize >= source.len() {
                    break;
                }
                let (src, dest) = (src_col - count, dest_col - count);
                group[dest_line as usize].cells_mut()[dest..dest + count]
                    .clone_from_slice(&source[src_line as usize].cells()[src..src + count]);
                dest_col -= count;
                if dest_col == 0 {
                    dest_line -= 1;
                    dest_col = length_at(&lengths, dest_line);
                }
                src_col -= count;
                if src_col == 0 {
                    src_line -= 1;
                    src_col = wrapped_len(&source, src_line.max(0) as usize, old_cols);
                }
            }
            // A wide character that wrapped leaves the end of its row empty;
            // so does a row whose cells moved left, past its new length.
            for (row, &length) in group.iter_mut().zip(&lengths) {
                row.replace_cells(length, old_cols, &null, false);
            }
            let end = group.len() - 1;
            group[end].keep_filled(source[len - 1].filled());
            let new_rows = group.split_off(len);
            for (i, row) in group.into_iter().enumerate() {
                self.ring.lines[first + i] = row;
            }
            if !new_rows.is_empty() {
                to_insert.push((first + len + count_to_insert, new_rows));
                count_to_insert += added;
            }

            let mut adjustments = lines_to_add - trimmed;
            while adjustments > 0 {
                adjustments -= 1;
                if ybase == 0 && !beyond {
                    if self.y < rows - 1 {
                        self.y += 1;
                        kept -= 1;
                    } else {
                        ybase += 1;
                    }
                } else if ybase < max.min(kept + count_to_insert).saturating_sub(rows) {
                    ybase += 1;
                }
            }
            let moved = (*saved as isize + lines_to_add).max(0) as usize;
            *saved = moved.min(ybase + rows - 1);
            y -= 1;
        }
        self.ring.lines.truncate(kept);
        if !to_insert.is_empty() {
            self.insert_rows(to_insert, count_to_insert, max);
        }
    }

    /// Puts the reflow's new rows in place in one pass, from the bottom; the
    /// oldest lines past `max` leave.
    fn insert_rows(&mut self, mut to_insert: Vec<(usize, Vec<Row>)>, count: usize, max: usize) {
        let mut originals: Vec<Option<Row>> = self.ring.lines.drain(..).map(Some).collect();
        let original_len = originals.len();
        let new_len = max.min(original_len + count);
        let mut out: Vec<Option<Row>> = (0..new_len).map(|_| None).collect();
        let mut original = original_len as isize - 1;
        let mut inserted = 0;
        let mut next = 0;
        let mut i = (max - 1).min(original_len + count - 1) as isize;
        while i >= 0 {
            match to_insert.get_mut(next) {
                Some((start, rows)) if *start as isize > original + inserted => {
                    let rows = mem::take(rows);
                    inserted += rows.len() as isize;
                    for row in rows.into_iter().rev() {
                        if i >= 0 {
                            out[i as usize] = Some(row);
                        }
                        i -= 1;
                    }
                    i += 1;
                    next += 1;
                }
                _ => {
                    out[i as usize] = originals.get_mut(original as usize).and_then(Option::take);
                    original -= 1;
                }
            }
            i -= 1;
        }
        let cols = self.cols;
        self.ring.lines = out
            .into_iter()
            .map(|row| row.unwrap_or_else(|| Row::new(cols, &Cell::default(), false)))
            .collect();
    }
}

/// `destLineLengths[index]`, 0 past either end.
fn length_at(lengths: &[usize], index: isize) -> usize {
    usize::try_from(index)
        .ok()
        .and_then(|index| lengths.get(index))
        .copied()
        .unwrap_or(0)
}

/// A cell of a wrapped line: its row in the line's rows, and its column.
#[derive(Clone, Copy)]
struct Place {
    row: usize,
    col: usize,
}

/// `copyCellsFrom`: `count` cells from `src` to `dest`.
fn copy_cells(group: &mut [Row], src: Place, dest: Place, count: usize) {
    if count == 0 {
        return;
    }
    let cells = group[src.row].cells()[src.col..src.col + count].to_vec();
    group[dest.row].cells_mut()[dest.col..dest.col + count].clone_from_slice(&cells);
}

/// `reflowSmallerGetNewLineLengths`: the length of each row a wrapped line
/// takes at `cols` columns; a row whose last cell would hold half a wide
/// character ends one cell early.
fn new_line_lengths(group: &[Row], old_cols: usize, cols: usize) -> Vec<usize> {
    let needed: usize = (0..group.len())
        .map(|i| wrapped_len(group, i, old_cols))
        .sum();
    let mut lengths = Vec::new();
    let (mut src_col, mut src_line, mut available) = (0, 0, 0);
    while available < needed {
        if needed - available < cols {
            lengths.push(needed - available);
            break;
        }
        src_col += cols;
        // xterm steps one row: its rows give `old_cols` cells less one at
        // most, never fewer than `cols`. A row a wider cluster wrapped from
        // gives fewer, so the step goes on.
        loop {
            let old_len = wrapped_len(group, src_line.min(group.len() - 1), old_cols);
            if src_col <= old_len || src_line + 1 >= group.len() {
                break;
            }
            src_col -= old_len;
            src_line += 1;
        }
        let ends_with_wide = group
            .get(src_line)
            .and_then(|row| row.cells().get(src_col.wrapping_sub(1)))
            .is_some_and(|cell| cell.width() == 2);
        if ends_with_wide {
            src_col -= 1;
        }
        let length = if ends_with_wide { cols - 1 } else { cols };
        lengths.push(length);
        available += length;
    }
    lengths
}
