//! A rectangle's text: the same columns of each row between its corners, a
//! line for each, as a view of its width shows the rows.
//!
//! Either corner may set where the columns start or end, so both are found
//! before any text is taken. The upper one is in the first line read. The
//! lower one is in the last portion, which is read first too, for that
//! alone, when it is not the only one.

use std::ops::ControlFlow;

use keepdeck_vt::{RowId, RowStart, SnapshotLine};

use crate::domain::clipboard::Text;
use crate::domain::frame::area::{Area, Corner};
use crate::domain::frame::TextPoint;
use crate::domain::selection::Selection;

/// A rectangle of the lines read, and what is known of it so far.
pub(super) struct Rectangle {
    /// Its corners' points, the older line's first.
    pub upper: TextPoint,
    pub lower: TextPoint,
    /// The width its rows are laid out at.
    width: usize,
    corner: Option<Corner>,
    /// Its rows and columns, once both corners are found.
    area: Option<Area>,
    /// Where the rows of the line being read start.
    starts: Vec<u32>,
}

impl Rectangle {
    /// `selection`'s, in a view `width` wide.
    pub fn new(selection: &Selection, width: usize) -> Self {
        let (a, b) = selection.range();
        Self {
            upper: a.min(b),
            lower: a.max(b),
            // As a view is laid out: no narrower than a cell.
            width: width.max(1),
            corner: None,
            area: None,
            starts: Vec::new(),
        }
    }

    /// Whether its lower corner is found.
    pub fn cornered(&self) -> bool {
        self.corner.is_some()
    }

    /// Both its corners are found.
    pub fn placed(&self) -> bool {
        self.area.is_some()
    }

    /// Looks for its lower corner in `line`; breaks once past it.
    pub fn find_corner(&mut self, line: &SnapshotLine<'_>) -> ControlFlow<()> {
        if line.number < self.lower.line {
            return ControlFlow::Continue(());
        }
        if line.number == self.lower.line {
            self.corner = Some(self.corner_of(self.lower, line));
        }
        ControlFlow::Break(())
    }

    /// Adds to `text` its part of each row of `line`, the next one, its first
    /// the upper corner's. Breaks once no line after is wanted: it has ended,
    /// covers no column or lacks a corner, or the text is past its limit.
    pub fn copy(&mut self, text: &mut Text, line: &SnapshotLine<'_>) -> ControlFlow<()> {
        if self.area.is_none() && line.number == self.upper.line {
            let upper = self.corner_of(self.upper, line);
            self.area = self.corner.map(|lower| Area::between(upper, lower));
        }
        let Some(area) = self.area.as_ref().filter(|area| !area.is_empty()) else {
            return ControlFlow::Break(());
        };
        if line.number > self.lower.line {
            return ControlFlow::Break(());
        }
        line.row_starts(self.width, &mut self.starts);
        for (sub, &start) in (0..).zip(&self.starts) {
            let row = RowStart {
                id: RowId {
                    line: line.number,
                    sub,
                },
                start,
            };
            let end = self.starts.get(sub as usize + 1).copied();
            if let Some(cells) = area.cells(row, end) {
                let from = line.text.byte_at(cells.start);
                let to = line.text.byte_at(cells.end).max(from);
                text.push_row(&line.text.text()[from..to])?;
            }
        }
        if line.number == self.lower.line {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    fn corner_of(&self, point: TextPoint, line: &SnapshotLine<'_>) -> Corner {
        Corner::of(point, line.row_holding(point.col, self.width), self.width)
    }
}
