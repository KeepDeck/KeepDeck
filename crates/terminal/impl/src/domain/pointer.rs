//! The pointer over a view: what the page tells of it, what lies under it
//! in the view's text, and the cursor it shows there.
//!
//! - **Under the pointer** ([`hit`]) is the row of the view it is over —
//!   the first or the last row shown when it is above or below the view —
//!   and in it the cell under it, the boundary between cells nearest to
//!   it (xterm's half-cell rounding; a wide character's tail is its
//!   head's, so a boundary on it moves past it), the word and the line
//!   there, and the link on that cell.
//! - **In the frame drawn** ([`Place`]) the same cell and boundary are told
//!   by the frame alone, with nothing of the history read.
//! - **A drag past the view** scrolls it by xterm's amount: one line, and
//!   up to fourteen more as the pointer goes up to 50 points past its
//!   edge ([`drag_scroll`]).
//! - **The cursor** ([`cursor`]): the default one over the scrollbar; a
//!   pointer over a link; a crosshair while Option is held over the view
//!   with the focus (a rectangle's); the default one while the program
//!   hears the mouse; else the text's.

mod place;
#[cfg(test)]
mod tests;

pub use place::Place;

use std::ops::ControlFlow;
use std::time::Duration;

use keepdeck_vt::{Mods, Toward, VtEmulator};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::frame::{self, TextPoint, Viewport};
use super::gesture::CssPoint;
use super::links::{self, Found, Link};
use super::selection::{self, Unit, Word, LINE_END};
use super::views::Metrics;

/// The buttons a pointer event names: the one pressed or released, or the
/// one held as it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Button {
    Left,
    Middle,
    Right,
    /// A move with no button held.
    None,
}

/// What the pointer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Action {
    Down,
    Move,
    Up,
}

/// A pointer event over a view: where — CSS px from the view's top-left
/// corner, outside it while a drag goes on — which button did what, the
/// clicks in a row (the DOM's `detail`), and the modifiers held.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Pointer {
    pub at: CssPoint,
    pub button: Button,
    pub action: Action,
    pub clicks: u32,
    #[serde(with = "held")]
    #[ts(as = "Held")]
    pub mods: Mods,
}

/// The modifiers held, as the page names them: Cmd is `meta`, Option
/// `alt`.
#[derive(Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
struct Held {
    shift: bool,
    alt: bool,
    ctrl: bool,
    meta: bool,
}

/// The modifiers the page sends, read as keepdeck-vt's.
mod held {
    use keepdeck_vt::Mods;
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(page: D) -> Result<Mods, D::Error> {
        let super::Held {
            shift,
            alt,
            ctrl,
            meta,
        } = super::Held::deserialize(page)?;
        Ok(Mods {
            shift,
            alt,
            ctrl,
            meta,
        })
    }
}

/// The cursor the pointer shows over a view, a code the page maps to CSS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum CursorKind {
    #[default]
    Text,
    Pointer,
    Default,
    Crosshair,
}

/// What the pointer over a view shows: its cursor, and whether a link is
/// under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hover {
    pub cursor: CursorKind,
    pub link: bool,
}

/// What lies under a pointer in a view's text: none when the view shows
/// no row, or when it was not read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hit {
    pub text: Option<TextHit>,
    /// The link on the cell under it: a link exactly there.
    pub link: Option<Found>,
}

/// The text under a pointer: the cell, the boundary nearest to it, its
/// row, the word there (none past the view's last column), the whole
/// line, and how far a drag scrolls the view (0 over it; positive below
/// it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextHit {
    pub cell: TextPoint,
    pub point: TextPoint,
    pub row: Unit,
    pub word: Option<Word>,
    pub line: Unit,
    pub beyond: i32,
}

/// How often a drag past the view scrolls it, as xterm's.
pub const DRAG_TICK: Duration = Duration::from_millis(50);

/// How long after Option and the button went down a release still moves
/// the cursor, as xterm's.
pub const ALT_CLICK: Duration = Duration::from_millis(500);

/// How far past the view, in points, a drag scrolls at its fastest, and
/// how many lines a tick scrolls then.
const DRAG_FAR: f64 = 50.0;
const DRAG_LINES: f64 = 15.0;

/// How many lines a drag `y` points down a view `height` points tall
/// scrolls it each tick: none over the view (its edges too); else a line,
/// and as many more, up to 14, as it is far past the edge — negative
/// above it.
pub fn drag_scroll(y: f64, height: f64) -> i32 {
    // Not a number is over it.
    if !(y < 0.0 || y > height) {
        return 0;
    }
    let off = if y > height { y - height } else { y };
    let off = off.clamp(-DRAG_FAR, DRAG_FAR) / DRAG_FAR;
    // JavaScript's `Math.round`: halves up.
    let more = (off * (DRAG_LINES - 1.0) + 0.5).floor();
    off.signum() as i32 + more as i32
}

/// The cursor over a view: over its scrollbar (`bar`) or not, a link
/// under it, Option held over the view with the focus, the program
/// hearing the mouse.
pub fn cursor(bar: bool, link: bool, crosshair: bool, tracking: bool) -> CursorKind {
    if bar {
        CursorKind::Default
    } else if link {
        CursorKind::Pointer
    } else if crosshair {
        CursorKind::Crosshair
    } else if tracking {
        CursorKind::Default
    } else {
        CursorKind::Text
    }
}

/// What lies under `at` in a view `width` cells wide and `rows` tall that
/// shows `screen` through `viewport`, on cells of `metrics`.
pub fn hit(
    screen: &mut VtEmulator,
    width: usize,
    rows: usize,
    viewport: Viewport,
    metrics: Metrics,
    at: CssPoint,
) -> Hit {
    let Some(under) = under(screen, width, rows, viewport, metrics, at) else {
        return Hit::default();
    };
    let Under {
        row,
        cell,
        round,
        mut links,
    } = under;
    let line = cell.line;
    let mut word = None;
    screen.scan(line, Toward::Newer, |_, text| {
        word = selection::word_at(text, line, row.start.col + round, row, width as u32);
        ControlFlow::Break(())
    });
    let cols = screen.view().cols();
    links.extend(links::around(screen, line, cols));
    let height = metrics.row_pt().map_or(0.0, |row_pt| rows as f64 * row_pt);
    Hit {
        text: Some(TextHit {
            cell,
            point: TextPoint {
                line,
                col: row.start.col + round,
            },
            row,
            word,
            line: selection::line_of(screen, line),
            beyond: drag_scroll(at.y, height),
        }),
        link: links::link_at(&links, cell, 0).cloned(),
    }
}

/// The link a click at `at` in the view [`hit`] reads opens: one on the
/// cell under it, else one a cell from it ([`links::PAD`]).
pub fn link(
    screen: &mut VtEmulator,
    width: usize,
    rows: usize,
    viewport: Viewport,
    metrics: Metrics,
    at: CssPoint,
) -> Option<Link> {
    let Under {
        cell, mut links, ..
    } = under(screen, width, rows, viewport, metrics, at)?;
    let cols = screen.view().cols();
    links.extend(links::around(screen, cell.line, cols));
    links::link_at(&links, cell, links::PAD).map(|found| found.link.clone())
}

/// The row of a view under a pointer, the cell under it and the boundary
/// nearest to it — a column of the row — and the hyperlinks of the row.
struct Under {
    row: Unit,
    cell: TextPoint,
    round: u32,
    links: Vec<Found>,
}

fn under(
    screen: &mut VtEmulator,
    width: usize,
    rows: usize,
    viewport: Viewport,
    metrics: Metrics,
    at: CssPoint,
) -> Option<Under> {
    metrics.row_pt()?;
    let cell_pt = f64::from(metrics.cell.width) / metrics.scale;
    if !(cell_pt > 0.0 && cell_pt.is_finite()) || width == 0 {
        return None;
    }
    let view = screen.view_at(width);
    let held = view.held();
    if held == 0 {
        return None;
    }
    let (first, offset_px) = frame::origin(&view, viewport, rows.max(1));
    // The rows shown: one more while the first is a part above the edge.
    let shown = rows.max(1) + usize::from(offset_px > 0.0);
    let y = (at.y * metrics.scale + offset_px) / f64::from(metrics.cell.height);
    let down = if y > 0.0 { y.floor() as usize } else { 0 };
    let index = (first + down.min(shown - 1)).min(held - 1);
    let mut pair = view.rows(index..(index + 2).min(held));
    let row = pair.next()?;
    let end = match pair.next() {
        Some(next) if next.id.line == row.id.line => next.start,
        _ => LINE_END,
    };
    let x = at.x / cell_pt;
    let floor = if x > 0.0 { x.floor() as usize } else { 0 };
    let floor = floor.min(width - 1) as u32;
    // xterm's `ceil((x + w/2) / w) - 1`, from the first column to past the
    // last.
    let round = (x + 0.5).ceil() - 1.0;
    let round = if round > 0.0 { round as usize } else { 0 };
    let mut round = round.min(width);
    if row
        .row
        .cells()
        .get(round)
        .is_some_and(|cell| cell.flags().wide_char_spacer())
    {
        round += 1;
    }
    let point = |col: u32| TextPoint {
        line: row.id.line,
        col,
    };
    Some(Under {
        row: Unit {
            start: point(row.start),
            end: point(end),
        },
        cell: point(row.start + floor),
        round: round as u32,
        links: links::hyperlinks(&row),
    })
}
