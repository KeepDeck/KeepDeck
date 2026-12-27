//! A rectangle's text: the same columns of each row between its corners, a
//! line for each, as a view of its width shows the rows.
//!
//! Either corner may set where the columns start or end, so both are found
//! before any text is taken. The upper one is in the first line read. The
//! lower one is in the last portion, which is read first too, for that
//! alone, when it is not the only one.
//!
//! A rectangle within one line of the buffer may be read at once as well, for
//! the one line of text it holds ([`one_line`]), by the same corners and
//! columns.
//!
//! What it takes of a line's rows is found in one walk over the line's
//! clusters ([`Parts`]), however many rows there are.

#[cfg(test)]
mod tests;

use std::iter::Peekable;
use std::ops::{ControlFlow, Range};

use keepdeck_vt::{Cluster, LineNo, LineText, RowId, RowStart, SnapshotLine, VtEmulator};

use crate::domain::clipboard::{Clip, Refused, Text};
use crate::domain::frame::area::{Area, Corner};
use crate::domain::frame::TextPoint;
use crate::domain::selection::Unit;

/// A rectangle of the lines read, and what is known of it so far.
pub(super) struct Rectangle {
    /// Its corners (`Selection::corners`), the older line's first.
    upper: Unit,
    lower: Unit,
    /// The width its rows are laid out at.
    width: usize,
    corner: Option<Corner>,
    /// Its rows and columns, once both corners are found.
    area: Option<Area>,
    /// Where the rows of the line being read start.
    starts: Vec<u32>,
}

impl Rectangle {
    /// The one between `corners`, in a view `width` wide.
    pub fn new(corners: [Unit; 2], width: usize) -> Self {
        let [a, b] = corners;
        let (upper, lower) = if a.start <= b.start { (a, b) } else { (b, a) };
        Self {
            upper,
            lower,
            // As a view is laid out: no narrower than a cell.
            width: width.max(1),
            corner: None,
            area: None,
            starts: Vec::new(),
        }
    }

    /// The lines of its corners, the older one first.
    pub fn lines(&self) -> (LineNo, LineNo) {
        (self.upper.start.line, self.lower.start.line)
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
        let (_, last) = self.lines();
        if line.number < last {
            return ControlFlow::Continue(());
        }
        if line.number == last {
            self.corner = Some(self.corner_of(self.lower, line));
        }
        ControlFlow::Break(())
    }

    /// Adds to `text` its part of each row of `line`, the next one, its first
    /// the upper corner's. Breaks once no line after is wanted: it has ended,
    /// covers no column or lacks a corner, or the text is past its limit.
    pub fn copy(&mut self, text: &mut Text, line: &SnapshotLine<'_>) -> ControlFlow<()> {
        let (first, last) = self.lines();
        if self.area.is_none() && line.number == first {
            let upper = self.corner_of(self.upper, line);
            self.area = self.corner.map(|lower| Area::between(upper, lower));
        }
        let Some(area) = self.area.as_ref().filter(|area| !area.is_empty()) else {
            return ControlFlow::Break(());
        };
        if line.number > last {
            return ControlFlow::Break(());
        }
        line.row_starts(self.width, &mut self.starts);
        let mut parts = parts_of(&line.text);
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
                text.push_row(parts.next(cells))?;
            }
        }
        if line.number == last {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    fn corner_of(&self, corner: Unit, line: &SnapshotLine<'_>) -> Corner {
        let row = line.row_holding(corner.start.col, self.width);
        Corner::of(corner.end, row, self.width)
    }
}

/// The text of a line's cells, asked for in order: each cluster is walked over
/// once, whatever is asked. The cells an area takes of a line's rows, one row
/// after another, are in order: those of a row end no farther than the next
/// one starts.
struct Parts<'a, C: Iterator<Item = Cluster>> {
    text: &'a str,
    /// The clusters from the one that holds the cell asked for last.
    clusters: Peekable<C>,
}

fn parts_of<'a>(line: &LineText<'a>) -> Parts<'a, impl Iterator<Item = Cluster> + 'a> {
    Parts {
        text: line.text(),
        clusters: line.clusters().peekable(),
    }
}

impl<'a, C: Iterator<Item = Cluster>> Parts<'a, C> {
    /// The text of `cells`, which start no nearer than the ones before ended.
    fn next(&mut self, cells: Range<u32>) -> &'a str {
        let from = self.byte_at(cells.start);
        let to = self.byte_at(cells.end);
        &self.text[from..to]
    }

    /// The byte of the text `cell` stands at, no nearer than the one before,
    /// as [`LineText::byte_at`] tells it: any cell of a cluster is at its
    /// first byte, one past them all at the text's end.
    fn byte_at(&mut self, cell: u32) -> usize {
        while self.clusters.next_if(|cluster| cluster.cells.end <= cell).is_some() {}
        self.clusters.peek().map_or(self.text.len(), |cluster| cluster.bytes.start)
    }
}

/// The text of the rectangle between `corners`, both on one line of `screen`,
/// in a view `width` wide, read at once; none when it holds none, or more than
/// one line of it. Refused when the line is not in memory, or past `limit`
/// bytes. No other line is read, and nothing is counted for it.
pub(crate) fn one_line(
    screen: &mut VtEmulator,
    corners: [Unit; 2],
    width: usize,
    limit: u32,
) -> Result<Option<Clip>, Refused> {
    let Rectangle {
        upper,
        lower,
        width,
        ..
    } = Rectangle::new(corners, width);
    let view = screen.view_for_step(width);
    let holding = |corner: Unit| {
        let TextPoint { line, col } = corner.start;
        let row = view.row_holding(line, col).ok().flatten();
        row.ok_or(Refused::Unreadable)
    };
    let (first, last) = (holding(upper)?, holding(lower)?);
    let area = Area::between(
        Corner::of(upper.end, first, width),
        Corner::of(lower.end, last, width),
    );
    if area.is_empty() {
        return Ok(None);
    }
    let count = (last.id.sub - first.id.sub) as usize + 1;
    let shown = view.display_rows(first.id, count).rows;
    if shown.len() < count {
        return Err(Refused::Unreadable);
    }
    let rows: Vec<_> = shown
        .iter()
        .map(|row| {
            let start = RowStart {
                id: row.id,
                start: row.start,
            };
            (start, row.end)
        })
        .collect();
    drop(shown);
    let mut text = Text::within(limit);
    let only = upper.start.line;
    text.read(screen, only, only, |text, number, line| {
        if number == only {
            let mut parts = parts_of(line);
            for &(row, end) in &rows {
                if let Some(cells) = area.cells(row, end) {
                    text.push_row(parts.next(cells))?;
                }
                if text.breaks() {
                    break;
                }
            }
        }
        ControlFlow::Break(())
    })?;
    if text.breaks() {
        return Ok(None);
    }
    text.done()
}
