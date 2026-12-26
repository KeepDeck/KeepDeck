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
//!   along the whole line, over the pieces it is held in ([`run_on`]); a
//!   space spreads over the spaces of its row alone ([`word_at`]).
//! - **Its lifetime.** The history's eviction moves a point above the
//!   first line held onto it, and drops a selection wholly above it
//!   ([`Selection::clamp`]), and a resize that gives its text other numbers
//!   takes it along ([`Selection::carried`]); the rest is the views'.
//! - **Its text** is read along the lines, each line's pieces joined
//!   ([`Unit::copy`]), or row by row for a rectangle, as the clipboard's
//!   [`Text`] builds a copy ([`super::copies::gathering`]).

#[cfg(test)]
mod tests;

use std::ops::ControlFlow;

use keepdeck_vt::{clusters, LineNo, LineText, Shift, Toward, VtEmulator};
use serde::Deserialize;
use ts_rs::TS;

use super::clipboard::{Clip, Refused, Text};
use super::frame::{Highlight, HighlightKind, Shape, TextPoint};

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
    /// Adds to `text` what the stretch takes of `piece`, line `line`, the
    /// lines given in order from its first one on. Breaks once no line after
    /// is wanted: the stretch has ended, or the text is past its limit.
    pub(super) fn copy(
        &self,
        text: &mut Text,
        line: LineNo,
        piece: &LineText<'_>,
    ) -> ControlFlow<()> {
        if line > self.end.line {
            return ControlFlow::Break(());
        }
        let from = if line == self.start.line {
            piece.byte_at(self.start.col)
        } else {
            0
        };
        let to = if line == self.end.line {
            piece.byte_at(self.end.col)
        } else {
            piece.text().len()
        };
        text.push_part(piece, from..to.max(from))?;
        if line == self.end.line {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    /// The empty stretch at `point`: a boundary between cells.
    pub fn at(point: TextPoint) -> Unit {
        Unit {
            start: point,
            end: point,
        }
    }

    /// The same text once `shifts` moved it. Where a resize divided a line, a
    /// start goes with the text after it, and an end stays with the text
    /// before it.
    pub(super) fn carried(self, shifts: &[Shift]) -> Unit {
        let end = |point: TextPoint, shift: &Shift| {
            if point.col > 0 && (point.line, point.col) == shift.from {
                point
            } else {
                carry(point, shift)
            }
        };
        Unit {
            start: shifts.iter().fold(self.start, carry),
            end: shifts.iter().fold(self.end, end),
        }
    }
}

/// Where the text at `point` stands after `shift`. A line's end stays one,
/// but for a line that goes on now: past its end is where it does.
fn carry(point: TextPoint, shift: &Shift) -> TextPoint {
    let (onto, end) = shift.to;
    if point.line == onto && onto < shift.from.0 {
        return TextPoint {
            col: point.col.min(end),
            ..point
        };
    }
    // The line's end is no cell to count from: its line alone moves.
    let ends = point.col == LINE_END;
    let cell = if ends { shift.from.1 } else { point.col };
    let (line, col) = shift.carry((point.line, cell));
    TextPoint {
        line,
        col: if ends { LINE_END } else { col },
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

    /// A rectangle's corners, the anchor's and the head's; none of another
    /// selection. The column of each is that of its `end`, on the row that
    /// holds its `start`: the same boundary, but at the right edge of a row,
    /// whose last cell `start` is.
    pub(crate) fn corners(&self) -> Option<[Unit; 2]> {
        self.rect.then_some([self.anchor, self.head])
    }

    /// Its two points: a rectangle's corners' boundaries — the anchor's and
    /// the head's — else the first start and the last end, in reading order.
    pub fn range(&self) -> (TextPoint, TextPoint) {
        if self.rect {
            (self.anchor.end, self.head.end)
        } else {
            (
                self.anchor.start.min(self.head.start),
                self.anchor.end.max(self.head.end),
            )
        }
    }

    /// Whether it may select anything: between two points there is something,
    /// but between a rectangle's corners there may be no column all the same,
    /// which the rows they stand on tell alone (`Area`).
    pub fn has(&self) -> bool {
        let (start, end) = self.range();
        self.corners().map_or(start != end, |[a, b]| a != b)
    }

    /// Whether `point` lies in it, read in reading order from its start
    /// to its end.
    pub fn holds(&self, point: TextPoint) -> bool {
        let (start, end) = self.range();
        let (start, end) = (start.min(end), start.max(end));
        start <= point && point < end
    }

    /// At most one cell of one line: what an Option+click may leave and
    /// still move the cursor. Whether a rectangle is on one row too, the view
    /// tells.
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

    /// The same selection once `shifts` moved its text, its anchor and its
    /// head as they were. A boundary alone where a line was divided stays on
    /// the side the selection has its text; a rectangle's corner stays on the
    /// row that holds its cell.
    pub fn carried(self, shifts: &[Shift]) -> Selection {
        let unit = |unit: Unit, other: Unit| {
            let moved = unit.carried(shifts);
            if unit.start != unit.end {
                moved
            } else if !self.rect && other.start < unit.start {
                Unit::at(moved.end)
            } else {
                Unit::at(moved.start)
            }
        };
        Selection {
            anchor: unit(self.anchor, self.head),
            head: unit(self.head, self.anchor),
            ..self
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
///   of it up to a separator, along the whole of `text`: past its edges the
///   word may go on in the pieces beside it ([`run_on`]).
pub fn word_at(text: &LineText<'_>, line: LineNo, cell: u32, row: Unit, cols: u32) -> Option<Word> {
    if cell.saturating_sub(row.start.col) >= cols {
        return None;
    }
    let point = |col| TextPoint { line, col };
    let body = text.text();
    let byte = text.byte_at(cell);
    // One pass, with no list of the clusters: where the spaces and the word
    // that reach the one read last start, until the cell's is found; then how
    // far its own go.
    let (mut spaces, mut word) = (None, None);
    let mut found: Option<(usize, usize, bool)> = None;
    let mut at = 0;
    for (cluster, _) in clusters(body, usize::MAX) {
        let start = at;
        at += cluster.len();
        let space = cluster == " ";
        let goes_on = |blank: bool| if blank { space } else { !separates(cluster) };
        match &mut found {
            Some((_, end, blank)) if goes_on(*blank) => *end = at,
            Some(_) => break,
            None => {
                let run = if space { spaces } else { word };
                if at > byte {
                    // Whatever it is, the cell's cluster is taken.
                    found = Some((run.unwrap_or(start), at, space));
                }
                spaces = goes_on(true).then(|| spaces.unwrap_or(start));
                word = goes_on(false).then(|| word.unwrap_or(start));
            }
        }
    }
    let (start, end, blank) = match found {
        Some((start, end, blank)) => (text.cell_at(start), text.cell_at(end), blank),
        // Past the end: the spaces it ends with, then the row's empty cells.
        None => (text.cell_at(spaces.unwrap_or(body.len())), LINE_END, true),
    };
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

/// What a piece of a line has of a word that comes into it over its edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// The cell the word starts at there, or ends at.
    pub edge: u32,
    /// All of the piece is the word's: it may go on past it.
    pub all: bool,
}

/// How far a word that goes on `toward` older or newer text from the piece
/// beside it goes in `text`; none when a separator stands at that edge.
pub fn run_on(text: &LineText<'_>, toward: Toward) -> Option<Run> {
    let body = text.text();
    let (mut at, mut start) = (0, 0);
    for (cluster, _) in clusters(body, usize::MAX) {
        let from = at;
        at += cluster.len();
        if !separates(cluster) {
            continue;
        }
        if toward == Toward::Newer {
            return (from > 0).then(|| Run {
                edge: text.cell_at(from),
                all: false,
            });
        }
        start = at;
    }
    let (edge, all) = match toward {
        Toward::Older if start > 0 && start == body.len() => return None,
        Toward::Older if start == 0 => (0, true),
        Toward::Older => (text.cell_at(start), false),
        Toward::Newer => (text.cell_at(body.len()), true),
    };
    Some(Run { edge, all })
}

/// The text of `stretch` when it lies within one line, over the pieces that is
/// held in, read from `screen` at once; none when it holds none, or another
/// line starts in it, which is not read. Refused when a piece of it is not in
/// memory, or past `limit` bytes, before more of it is read.
pub fn one_line(
    screen: &mut VtEmulator,
    stretch: Unit,
    limit: u32,
) -> Result<Option<Clip>, Refused> {
    let (first, last) = (stretch.start.line, stretch.end.line);
    let mut text = Text::within(limit);
    let mut one = true;
    text.read(screen, first, last, |text, line, piece| {
        one = line == first || piece.continues();
        if one {
            stretch.copy(text, line, piece)
        } else {
            ControlFlow::Break(())
        }
    })?;
    if one {
        text.done()
    } else {
        Ok(None)
    }
}
