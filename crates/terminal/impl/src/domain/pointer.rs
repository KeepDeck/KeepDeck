//! The pointer over a view: what the page tells of it, what lies under it
//! in the view's text, and the cursor it shows there.
//!
//! - **Under the pointer** ([`hit`]) is the row of the view it is over —
//!   the first or the last row shown when it is above or below the view —
//!   and in it the cell under it, the boundary between cells nearest to
//!   it (xterm's half-cell rounding; a wide character's tail is its
//!   head's, so a boundary on it moves past it), the word and the line
//!   there, and the link on that cell.
//!   Where it is, the frame drawn tells alone ([`Place`]). The word, the
//!   line and the link are read on the screen, and only while the row there
//!   reads as it was drawn ([`Reading`]).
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

use keepdeck_vt::{Mods, Need, ShownRow, Toward, VtEmulator};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::display::Drawn;
use super::frame::TextPoint;
use super::gesture::CssPoint;
use super::links::{self, Found, Link};
use super::selection::{self, Unit, Word};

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

/// The text under a pointer, where the frame drawn has it: the boundary
/// nearest to it, its row, how far a drag scrolls the view (0 over it;
/// positive below it), and what the row reads now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextHit {
    pub point: TextPoint,
    pub row: Unit,
    pub beyond: i32,
    pub reading: Reading,
}

/// What a row of the frame drawn reads on the screen now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// What was drawn: the word under the pointer (none past the view's last
    /// column), and the whole line.
    Same { word: Option<Word>, line: Unit },
    /// Something else, or it is gone: no more of it is known than where its
    /// cells were drawn.
    Changed,
    /// Not told: this record of it is not in memory.
    Need(Need),
}

impl TextHit {
    pub fn word(&self) -> Option<Word> {
        match self.reading {
            Reading::Same { word, .. } => word,
            Reading::Changed | Reading::Need(_) => None,
        }
    }

    pub fn line(&self) -> Option<Unit> {
        match self.reading {
            Reading::Same { line, .. } => Some(line),
            Reading::Changed | Reading::Need(_) => None,
        }
    }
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

/// What lies under `at` in the view `drawn` shows, a frame of `screen`;
/// `stands` while the screen is of the revision the frame was made from.
pub fn hit(screen: &mut VtEmulator, drawn: &Drawn, at: CssPoint, stands: bool) -> Hit {
    let Some(place) = Place::of(drawn, at) else {
        return Hit::default();
    };
    let text = |reading| TextHit {
        point: place.point,
        row: place.row,
        beyond: place.beyond,
        reading,
    };
    let links = match links_of(screen, drawn, &place, stands) {
        Ok(Some(links)) => links,
        Ok(None) => {
            return Hit {
                text: Some(text(Reading::Changed)),
                link: None,
            }
        }
        Err(need) => {
            return Hit {
                text: Some(text(Reading::Need(need))),
                link: None,
            }
        }
    };
    let line = place.row.start.line;
    let cols = u32::from(drawn.source.cols);
    let cell = word_cell(&place, cols);
    let mut word = None;
    screen.scan(line, Toward::Newer, |_, text| {
        word = selection::word_at(text, line, cell, place.row, cols);
        ControlFlow::Break(())
    });
    let line = selection::line_of(screen, line);
    let link = place.cell.and_then(|cell| links::link_at(&links, cell, 0));
    Hit {
        text: Some(text(Reading::Same { word, line })),
        link: link.cloned(),
    }
}

/// The link a click at `at` in the view [`hit`] reads opens: one on the
/// cell under it, else one a cell from it along its row ([`links::PAD`]).
/// None over a row that does not read as it was drawn.
pub fn link(screen: &mut VtEmulator, drawn: &Drawn, at: CssPoint, stands: bool) -> Option<Link> {
    let place = Place::of(drawn, at)?;
    let spot = place.spot?;
    let links = links_of(screen, drawn, &place, stands).ok()??;
    let links = links::on_row(links, place.row);
    links::link_at(&links, spot, links::PAD).map(|found| found.link.clone())
}

/// The links of the line under `place`, the row's hyperlinks first; none
/// when the row does not read on `screen` as `drawn` shows it. A frame's
/// history rows do not tell where their hyperlinks lead: once the screen is
/// of another revision a row with one has no link to give, as another may
/// stand there under the same text.
fn links_of(
    screen: &mut VtEmulator,
    drawn: &Drawn,
    place: &Place,
    stands: bool,
) -> Result<Option<Vec<Found>>, Need> {
    let row = &drawn.frame.rows[place.index];
    let (mut links, cols) = {
        let view = screen.view_for_step(usize::from(drawn.source.cols));
        let same = |now: &ShownRow<'_>| now.start == row.start && row.print.matches(&now.row);
        let Some(now) = view.row_of(row.id)?.filter(same) else {
            return Ok(None);
        };
        if !stands && !row.print.tells_uris() {
            return Ok(Some(Vec::new()));
        }
        (links::hyperlinks(&now), view.cols())
    };
    links.extend(links::around(screen, row.id.line, cols));
    Ok(Some(links))
}

/// The cell of `place`'s row whose word is under it, in a view `cols` wide:
/// the one after the boundary, or the row's last where the next row starts
/// there — but past the view's last column, which no word is under.
fn word_cell(place: &Place, cols: u32) -> u32 {
    let Unit { start, end } = place.row;
    let col = place.point.col;
    if col - start.col < cols {
        col.min(end.col.saturating_sub(1)).max(start.col)
    } else {
        col
    }
}
