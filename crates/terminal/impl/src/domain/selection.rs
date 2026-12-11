//! A view's selection, as xterm keeps one: its rules and the text it
//! copies.
//!
//! - **Points** are cells along a whole logical line ([`TextPoint`]): they
//!   mean the same text at every width and across a wipe of the history,
//!   whose line numbers are kept.
//! - **The kind** says what the pointer takes as it moves: a boundary
//!   between cells, a word, or a line — a selection of words or lines
//!   spans the one it started on and the one the pointer is on.
//! - **A rectangle** is read at the view's width: the rows between its two
//!   points' rows, the columns between their columns.
//! - **A word** is a run of what is not a separator — xterm's ` ()[]{}',"`
//!   and a backtick, an empty cell counting as a space — around the cell,
//!   along the whole line; a space spreads over the spaces of its row
//!   alone ([`word_at`]).
//! - **Its lifetime.** The history's eviction moves a point above the
//!   first line held onto it, and drops a selection wholly above it
//!   ([`Selection::clamp`]); the rest is the views'.
//! - **Its text** is read along the lines, each line's pieces joined, or
//!   row by row for a rectangle, as the clipboard's [`Text`] builds a copy
//!   ([`copy`]).

#[cfg(test)]
mod tests;

use std::ops::ControlFlow;

use keepdeck_vt::{clusters, LineNo, LineText, RowId, Toward, VtEmulator};
use serde::Deserialize;
use ts_rs::TS;

use super::clipboard::{Clip, Text};
use super::frame::{self, Highlight, HighlightKind, Shape, TextPoint};

/// A cell past every line's end: what a line's end, or a row's last, is
/// spanned to.
pub const LINE_END: u32 = u32::MAX;

/// What ends a word, as xterm's `wordSeparator` and a backtick.
pub const SEPARATORS: &str = " ()[]{}',\"`";

/// A selection the page asks of a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Select {
    /// The whole buffer ([`Selection::all`]).
    All,
}

/// What the pointer takes as it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cells,
    Words,
    Lines,
}

/// A stretch of text: from `start` to `end`, not included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    pub start: TextPoint,
    pub end: TextPoint,
}

impl Unit {
    /// The empty stretch at `point`: a boundary between cells.
    pub fn at(point: TextPoint) -> Unit {
        Unit {
            start: point,
            end: point,
        }
    }
}

/// A word at a cell, and whether it is spaces alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word {
    pub unit: Unit,
    pub blank: bool,
}

/// A view's selection: what it started on, what the pointer is on, the
/// kind it is made of, and whether it is a rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Unit,
    pub head: Unit,
    pub kind: Kind,
    pub rect: bool,
}

impl Selection {
    /// A selection that starts on `unit`, of `kind`.
    pub fn new(unit: Unit, kind: Kind, rect: bool) -> Selection {
        Selection {
            anchor: unit,
            head: unit,
            kind,
            rect,
        }
    }

    /// From the first held line's start to the last line's end.
    pub fn all(first: LineNo, last: LineNo) -> Selection {
        Selection {
            anchor: Unit::at(TextPoint {
                line: first,
                col: 0,
            }),
            head: Unit::at(TextPoint {
                line: last,
                col: LINE_END,
            }),
            kind: Kind::Cells,
            rect: false,
        }
    }

    /// The pointer on `head` now.
    pub fn to(self, head: Unit) -> Selection {
        Selection { head, ..self }
    }

    /// Its two points: a rectangle's corners — the anchor's and the
    /// head's — else the first start and the last end, in reading order.
    pub fn range(&self) -> (TextPoint, TextPoint) {
        if self.rect {
            (self.anchor.start, self.head.start)
        } else {
            (
                self.anchor.start.min(self.head.start),
                self.anchor.end.max(self.head.end),
            )
        }
    }

    /// Whether it selects anything: a rectangle some columns, a run some
    /// cells.
    pub fn has(&self) -> bool {
        let (start, end) = self.range();
        if self.rect {
            start.col != end.col
        } else {
            start != end
        }
    }

    /// Whether `point` lies in it, read in reading order from its start
    /// to its end.
    pub fn holds(&self, point: TextPoint) -> bool {
        let (start, end) = self.range();
        let (start, end) = (start.min(end), start.max(end));
        start <= point && point < end
    }

    /// At most one cell of one line: what an Option+click may leave and
    /// still move the cursor.
    pub fn small(&self) -> bool {
        let (start, end) = self.range();
        start.line == end.line && start.col.abs_diff(end.col) <= 1
    }

    /// How it is drawn.
    pub fn highlight(&self) -> Highlight {
        let (start, end) = self.range();
        Highlight {
            kind: HighlightKind::Selection,
            start,
            end,
            shape: if self.rect {
                Shape::Rect
            } else {
                Shape::Linear
            },
        }
    }

    /// Its points that stood above `first`, the first line the history
    /// holds now, moved to that line's start — none when all of it stood
    /// above it.
    pub fn clamp(self, first: LineNo) -> Option<Selection> {
        let (start, end) = self.range();
        if start.line.max(end.line) < first {
            return None;
        }
        let onto = |point: TextPoint| {
            if point.line < first {
                TextPoint {
                    line: first,
                    col: 0,
                }
            } else {
                point
            }
        };
        let unit = |unit: Unit| Unit {
            start: onto(unit.start),
            end: onto(unit.end),
        };
        Some(Selection {
            anchor: unit(self.anchor),
            head: unit(self.head),
            ..self
        })
    }
}

/// Whether a cluster ends a word.
fn separates(cluster: &str) -> bool {
    let mut chars = cluster.chars();
    matches!((chars.next(), chars.next()), (Some(ch), None) if SEPARATORS.contains(ch))
}

/// The word at cell `cell` of line `line`'s `text`, on a row of it that
/// spans `row` — none past the view's last column (`cols`):
///
/// - on a space, or past the text's end, the run of spaces around it, on
///   its row alone;
/// - else the cell's cluster, whatever it is, and the clusters either side
///   of it up to a separator, along the whole line.
pub fn word_at(text: &LineText<'_>, line: LineNo, cell: u32, row: Unit, cols: u32) -> Option<Word> {
    if cell.saturating_sub(row.start.col) >= cols {
        return None;
    }
    let point = |col| TextPoint { line, col };
    let body = text.text();
    // Each cluster's bytes, in order.
    let mut spans = Vec::new();
    let mut at = 0;
    for (cluster, _) in clusters(body, usize::MAX) {
        spans.push((at, at + cluster.len()));
        at += cluster.len();
    }
    let space = |index: usize| {
        let (start, end) = spans[index];
        &body[start..end] == " "
    };
    let byte = text.byte_at(cell);
    let index = spans.iter().position(|&(_, end)| end > byte);
    let blank = index.is_none_or(space);
    let (first, last) = match index {
        // Past the end: the spaces it ends with, then the row's empty cells.
        None => {
            let first = (0..spans.len()).rev().take_while(|&i| space(i)).last();
            (first, None)
        }
        Some(index) if blank => {
            let first = (0..=index).rev().take_while(|&i| space(i)).last();
            let last = (index..spans.len()).take_while(|&i| space(i)).last();
            (first, last)
        }
        Some(index) => {
            let words = |i: &usize| !separates(&body[spans[*i].0..spans[*i].1]);
            let first = (0..index).rev().take_while(words).last().unwrap_or(index);
            let last = (index + 1..spans.len())
                .take_while(words)
                .last()
                .unwrap_or(index);
            (Some(first), Some(last))
        }
    };
    let start = first.map_or(text.cell_at(body.len()), |first| {
        text.cell_at(spans[first].0)
    });
    let end = last.map_or(LINE_END, |last| text.cell_at(spans[last].1));
    let (start, end) = if blank {
        // A run of spaces stays on its row.
        (start.max(row.start.col), end.min(row.end.col))
    } else {
        (start, end)
    };
    Some(Word {
        unit: Unit {
            start: point(start),
            end: point(end),
        },
        blank,
    })
}

/// The whole logical line `line` is a piece of: from the start of its
/// first piece to the end of its last.
pub fn line_of(screen: &mut VtEmulator, line: LineNo) -> Unit {
    let mut first = line;
    screen.scan(line, Toward::Older, |at, text| {
        first = at;
        if text.continues() {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    });
    let mut last = line;
    screen.scan(line, Toward::Newer, |at, text| {
        if at != line && !text.continues() {
            return ControlFlow::Break(());
        }
        last = at;
        ControlFlow::Continue(())
    });
    Unit {
        start: TextPoint {
            line: first,
            col: 0,
        },
        end: TextPoint {
            line: last,
            col: LINE_END,
        },
    }
}

/// The text `selection` copies from `screen`, read at `width` for a
/// rectangle; none when it holds none.
pub fn copy(screen: &mut VtEmulator, selection: &Selection, width: usize) -> Option<Clip> {
    if !selection.has() {
        return None;
    }
    let mut text = Text::default();
    if selection.rect {
        rect(screen, selection, width, &mut text);
    } else {
        let (start, end) = selection.range();
        screen.scan(start.line, Toward::Newer, |line, piece| {
            if line > end.line {
                return ControlFlow::Break(());
            }
            let from = if line == start.line {
                piece.byte_at(start.col)
            } else {
                0
            };
            let to = if line == end.line {
                piece.byte_at(end.col)
            } else {
                piece.text().len()
            };
            text.push_part(piece, from..to.max(from));
            if line == end.line {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
    }
    text.done()
}

/// A rectangle's rows into `text`, each its own line: the same columns of
/// every row from the upper point's to the lower one's, at `width`.
fn rect(screen: &mut VtEmulator, selection: &Selection, width: usize, text: &mut Text) {
    let (a, b) = selection.range();
    // Each row's line and the cells of it the columns take.
    let rows: Vec<(LineNo, u32, u32)> = {
        let view = screen.view_at(width);
        let (Some(a), Some(b)) = (frame::locate(&view, a), frame::locate(&view, b)) else {
            return;
        };
        let (top, bottom) = (a.row.min(b.row), a.row.max(b.row));
        let (left, right) = (a.col.min(b.col), a.col.max(b.col));
        let shown: Vec<_> = view
            .rows(top..(bottom + 2).min(view.held()))
            .map(|row| (row.id, row.start))
            .collect();
        shown
            .iter()
            .take(bottom - top + 1)
            .enumerate()
            .map(|(index, &(RowId { line, .. }, start))| {
                let end = match shown.get(index + 1) {
                    Some(&(next, next_start)) if next.line == line => next_start,
                    _ => LINE_END,
                };
                let from = start.saturating_add(left).min(end);
                (line, from, start.saturating_add(right).min(end).max(from))
            })
            .collect()
    };
    let Some(&(first, ..)) = rows.first() else {
        return;
    };
    let mut pending = rows.iter().peekable();
    screen.scan(first, Toward::Newer, |line, piece| {
        while let Some(&(_, from, to)) = pending.next_if(|&&(at, ..)| at == line) {
            let from = piece.byte_at(from);
            text.push_row(&piece.text()[from..piece.byte_at(to).max(from)]);
        }
        match pending.peek() {
            Some(_) => ControlFlow::Continue(()),
            None => ControlFlow::Break(()),
        }
    });
}
