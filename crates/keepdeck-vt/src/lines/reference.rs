//! A history that is plainly right, for the store's property test: each line
//! kept as the rows it arrived in, its cells read and laid out by a naive
//! loop over them, as the store's format describes a line.

use std::collections::VecDeque;

use crate::{Cell, CellFlags, Row};

/// A held line: its number, the rows it arrived in and the rows the limit
/// counts.
#[derive(Clone, Debug)]
pub(super) struct RefLine {
    pub(super) number: u64,
    pub(super) rows: Vec<Row>,
    pub(super) arrival: u32,
}

/// One item of a line: a unit (a wide head, its spacer and its padding, on
/// the rows after it too when a narrowing cut it) or one other cell, with
/// the gap a unit left before it at its row's end.
struct Item {
    cells: Vec<Cell>,
    unit: bool,
    gap: Vec<Cell>,
}

/// How many cells row `i`, which has a row after it, gives its line: a wide
/// cluster that starts the next row wrapped early and left up to its span
/// less one empty cells after the last cluster of row `i`, its padding
/// included; those are no cells of the line.
fn given(rows: &[Row], i: usize, cols: usize) -> usize {
    let head = &rows[i + 1].cells()[0];
    if !head.is_wide() {
        return cols;
    }
    let mut covered = 0;
    for (x, cell) in rows[i].cells().iter().enumerate() {
        if cell.has_content() {
            covered = match cell.is_wide() {
                true => (x + cell.span(cols)).min(cols),
                false => x + 1,
            };
        }
    }
    cols - (head.span(cols) - 1).min(cols - covered)
}

/// An empty cell that is neither a wide head nor a spacer: a unit's
/// padding, when one stands before it.
fn pads(cell: &Cell) -> bool {
    !cell.has_content() && !cell.is_spacer() && !cell.is_wide()
}

/// A line's items, read from the rows it arrived in.
fn items(rows: &[Row]) -> Vec<Item> {
    let cols = rows[0].cells().len();
    let last = rows.len() - 1;
    let end_of = |i: usize| if i < last { given(rows, i, cols) } else { cols };
    let mut items = Vec::new();
    let mut gap = Vec::new();
    // The cells at the start of the rows ahead that a unit a narrowing cut
    // holds as its padding.
    let mut carried = 0;
    for (i, row) in rows.iter().enumerate() {
        let cells = row.cells();
        let end = end_of(i);
        let mut row_items = Vec::new();
        let mut x = carried.min(end);
        let padded = x > 0;
        carried -= x;
        while x < end {
            if cells[x].is_wide() {
                let span = cells[x].span(cols);
                let mut n = 2;
                while n < span && x + n < end && pads(&cells[x + n]) {
                    n += 1;
                }
                let mut unit = cells[x..x + n].to_vec();
                if x + n == end {
                    // Cut at the row's end, it holds the empty cells that
                    // start the rows after it, up to its span, one row
                    // after another.
                    let mut missing = cells[x].span(usize::MAX).saturating_sub(n);
                    for (j, next) in rows.iter().enumerate().skip(i + 1) {
                        let next = &next.cells()[..end_of(j)];
                        let count = next.iter().take(missing).take_while(|c| pads(c)).count();
                        unit.extend_from_slice(&next[..count]);
                        (carried, missing) = (carried + count, missing - count);
                        if count < next.len() {
                            break;
                        }
                    }
                }
                row_items.push(Item {
                    cells: unit,
                    unit: true,
                    gap: if x == 0 {
                        std::mem::take(&mut gap)
                    } else {
                        Vec::new()
                    },
                });
                x += n;
            } else {
                row_items.push(Item {
                    cells: vec![cells[x].clone()],
                    unit: false,
                    gap: Vec::new(),
                });
                x += 1;
            }
        }
        if i == last {
            // Trailing cells in the default attributes go, but the row's
            // first when rows come before it and no unit's padding gives
            // the row back.
            let keep = usize::from(last > 0 && !padded);
            while row_items.len() > keep
                && row_items
                    .last()
                    .is_some_and(|item| !item.unit && item.cells[0] == Cell::default())
            {
                row_items.pop();
            }
        }
        items.extend(row_items);
        gap = if i < last {
            cells[end..cols].to_vec()
        } else {
            Vec::new()
        };
    }
    items
}

/// The line that arrived in `rows`, laid out at `width` columns.
pub(super) fn layout(rows: &[Row], width: usize) -> Vec<Row> {
    let width = width.max(1);
    let exact = width == rows[0].cells().len();
    let mut out = Vec::new();
    let mut cells: Vec<Cell> = Vec::new();
    let mut wrapped = rows[0].wrapped();
    for item in items(rows) {
        let mut take = if item.unit {
            item.cells.len().min(width)
        } else {
            1
        };
        let room = width - cells.len();
        let gap_fits = !item.gap.is_empty() && item.gap.len() == room;
        // At its width, a unit that does not fit and left no gap was cut
        // at the row's end.
        if exact && item.unit && take > room && room > 0 && !gap_fits {
            take = room;
        }
        if take > room || (exact && gap_fits && !cells.is_empty()) {
            let fill = if gap_fits {
                item.gap[0].clone()
            } else {
                Cell::default()
            };
            cells.resize(width, fill);
            out.push(Row::of(std::mem::take(&mut cells), wrapped));
            wrapped = true;
        }
        for (k, cell) in item.cells.iter().enumerate() {
            let mut cell = cell.clone();
            if item.unit && k == 0 {
                cell.flags_mut().set(CellFlags::WIDE, take >= 2);
            }
            if k >= take {
                // A column the unit lost to the width: an empty cell that
                // starts the next row.
                cell.flags_mut().set(CellFlags::SPACER, false);
                if cells.len() == width {
                    out.push(Row::of(std::mem::take(&mut cells), wrapped));
                    wrapped = true;
                }
            }
            cells.push(cell);
        }
    }
    cells.resize(width, Cell::default());
    out.push(Row::of(cells, wrapped));
    out
}

/// The line's text: each item's cluster, an empty cell a space.
pub(super) fn text(rows: &[Row]) -> String {
    items(rows)
        .iter()
        .map(|item| {
            let head = &item.cells[0];
            if head.has_content() {
                head.cluster().collect()
            } else {
                " ".to_string()
            }
        })
        .collect()
}

/// The reference history: its lines, oldest first, the limit and the width.
#[derive(Clone, Debug)]
pub(super) struct Reference {
    pub(super) lines: VecDeque<RefLine>,
    pub(super) limit: usize,
    pub(super) width: usize,
    /// The limit dropped a line since it last rose.
    pub(super) cut: bool,
}

impl Reference {
    pub(super) fn arrival(&self) -> u64 {
        self.lines.iter().map(|line| u64::from(line.arrival)).sum()
    }

    /// Evicts the oldest lines while over the limit.
    pub(super) fn fit(&mut self) {
        while self.arrival() > self.limit as u64 {
            self.lines.pop_front();
            self.cut = true;
        }
    }

    pub(super) fn set_limit(&mut self, limit: usize) {
        if limit > self.limit {
            self.cut = false;
        }
        self.limit = limit;
        self.fit();
    }

    /// Every held row at the width, with its line's number and its place
    /// in the line.
    pub(super) fn rows(&self) -> Vec<(u64, u32, Row)> {
        self.lines
            .iter()
            .flat_map(|line| {
                layout(&line.rows, self.width)
                    .into_iter()
                    .enumerate()
                    .map(move |(sub, row)| (line.number, sub as u32, row))
            })
            .collect()
    }

    /// The held index of row `sub` of line `line`: its last row past its
    /// rows, the next held line's first row for a line not held, and the
    /// held rows' count past the last.
    pub(super) fn index_of(&self, line: u64, sub: u32) -> u64 {
        let mut before = 0;
        for held in &self.lines {
            let rows = layout(&held.rows, self.width).len() as u64;
            if held.number == line {
                return before + u64::from(sub).min(rows - 1);
            }
            if held.number > line {
                return before;
            }
            before += rows;
        }
        before
    }
}
