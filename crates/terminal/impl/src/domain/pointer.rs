//! The pointer over a view: what the page tells of it, what lies under it
//! in the view's text, and the cursor it shows there.
//!
//! - **Under the pointer** ([`Hit`]) is the row of the view it is over —
//!   the first or the last row shown when it is above or below the view —
//!   and in it the cell under it, the boundary between cells nearest to
//!   it (xterm's half-cell rounding; a wide character's tail is its
//!   head's, so a boundary on it moves past it), the word and the line
//!   there, and the link on that cell.
//!   Where it is, the frame drawn tells alone ([`Place`]). The word, the
//!   line and the link are read on the screen ([`super::under`]), each only
//!   when it is taken, and only while the rows there read as they were
//!   drawn.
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

use std::time::Duration;

use keepdeck_vt::{Mods, Need, ShownRow, VtEmulator};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::display::Drawn;
use super::frame::TextPoint;
use super::gesture::CssPoint;
use super::links::{self, Found, Link};
use super::selection::{Unit, Word};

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

impl Pointer {
    /// Whether it is a move that holds nothing.
    pub fn free(&self) -> bool {
        self.action == Action::Move && self.button == Button::None
    }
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
/// nearest to it, its row, and how far a drag there scrolls the view (0 over
/// it; positive below it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextHit {
    pub point: TextPoint,
    pub row: Unit,
    pub beyond: i32,
    /// The word there, if it was read: none past the view's last column.
    pub word: Option<Word>,
    /// The whole line there, if it was read.
    pub line: Option<Unit>,
}

impl TextHit {
    /// The text at `place`, with nothing of it read.
    pub fn of(place: &Place) -> TextHit {
        TextHit {
            point: place.point,
            row: place.row,
            beyond: place.beyond,
            word: None,
            line: None,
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

/// The link a click at `at` opens in the view `drawn` shows, a frame of
/// `screen`; `stands` while the screen is of the revision the frame was made
/// from. One on the cell under it, else one a cell from it along its row
/// ([`links::PAD`]); none over a row that does not read as it was drawn.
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
