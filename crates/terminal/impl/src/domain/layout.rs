//! Where the page shows terminals: the layout it sends whenever a terminal's
//! hole moves, resizes, shows or hides, or the dragged pane moves — one whole
//! snapshot per epoch — the views it lists with their terminals, which
//! the routes ([`super::routes`]) route, and the views it let go.

use std::collections::BTreeSet;

use keepdeck_lifecycle_api::SessionId;
use keepdeck_terminal_api::{cells_in, cells_of, CellFacts, Fit, HoleForm, StageArea};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A terminal view, as the page names it: one pane on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, TS)]
#[ts(export, export_to = "terminal/", type = "number")]
pub struct ViewId(pub u64);

/// The page's count of its layouts: each layout has a newer epoch than the
/// last, within one page life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, TS)]
#[ts(export, export_to = "terminal/", type = "number")]
pub struct Epoch(pub u64);

/// A rect in CSS px from the viewport's top-left.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct CssRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One shown view: its hole.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Placed {
    pub view: ViewId,
    pub rect: CssRect,
    /// The part of the hole that shows, when something covers the rest: the
    /// page's presentation clips a hole to whatever lies over it — a
    /// scroller's edge, a floating terminal surface — so no pane shows
    /// through another.
    pub clip: Option<CssRect>,
}

/// The pane being dragged, shown live above the page at `rect` (its content
/// scaled to fit, its aspect kept), `opacity` opaque.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Ghost {
    pub view: ViewId,
    pub rect: CssRect,
    pub opacity: f64,
}

/// Every shown view at one epoch. A view not listed is hidden: visibility is
/// membership, so a layout that is skipped loses nothing. A view listed twice
/// counts once, as first listed.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Layout {
    pub epoch: Epoch,
    pub shown: Vec<Placed>,
    /// A view shown above the page too, following the pointer; none while
    /// nothing is dragged. A layout written without it has none, as serde
    /// reads a missing `Option`.
    pub ghost: Option<Ghost>,
    /// The radius, in CSS px, of the blur the page puts over every hole — a
    /// dialog's or a peek's scrim, `backdrop-filter: blur()` over the whole
    /// page; 0 is sharp. One radius for the layout: every scrim the page has
    /// covers all of it. A layout written without it reads 0.
    #[serde(default)]
    pub blur: f64,
    /// The views the page let go since its layout before: their holes left
    /// the page — not hidden — and a view let go is never named again in
    /// this page life. A layout written without it names none.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub gone: Vec<ViewId>,
    /// The person holds a gesture over the deck's layout: every terminal's
    /// size stays as it is until it is let go. A layout written without it
    /// holds none.
    #[serde(default)]
    #[ts(as = "Option<bool>", optional)]
    pub held: bool,
    /// The stage's area, measured in the frame the holes were: what a
    /// tile's hole is a form of. A layout written without it, or with no
    /// stage on the page, has none.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub stage: Option<StageArea>,
}

/// One shown view, as the page's layout sends it: the terminal it shows,
/// the form of its hole when it is a tile's — the form the tile's first size
/// was counted by, which its view is counted by too — and whether the
/// person's input through it reaches the program. A view without input
/// still selects, copies, finds, scrolls and opens links: what reaches the
/// program through it is the views' to say. A row written without `form`
/// has none — one written with a size in cells reads so too — and a row
/// written without `input` takes input, as every view did before.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct ViewTerminal {
    pub view: ViewId,
    pub session: SessionId,
    #[serde(default)]
    pub form: Option<HoleForm>,
    #[serde(default = "takes_input")]
    pub input: bool,
}

/// What a view's `input` reads when the page did not write it.
fn takes_input() -> bool {
    true
}

/// What a view's cells are counted from: a tile's hole as its form at the
/// stage's area, so the view and the tile's first size count the same
/// inputs; any other hole as its box, in CSS px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Measure {
    /// A tile's hole: its form at the stage's area.
    Form { form: HoleForm, area: StageArea },
    /// Any other hole: its box.
    Rect { width: f64, height: f64 },
}

impl Measure {
    /// The cells the measured hole holds, counted with the display's
    /// `facts`.
    pub fn fit(&self, facts: &CellFacts) -> Fit {
        match self {
            Measure::Form { form, area } => cells_in(form, area, facts),
            Measure::Rect { width, height } => cells_of(*width, *height, facts),
        }
    }
}

/// One view of a terminal, as the layout lists it to that terminal: what
/// its cells are counted from, and whether the person's input through it
/// reaches the program.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listed {
    pub view: ViewId,
    pub measure: Measure,
    pub input: bool,
}

/// Where a view shows: in its hole below the page, or as the ghost above it.
/// Each slot is a pane of its own, drawn from the view's one Frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    Hole(ViewId),
    Ghost(ViewId),
}

impl Slot {
    /// The view the slot shows.
    pub fn view(self) -> ViewId {
        match self {
            Slot::Hole(view) | Slot::Ghost(view) => view,
        }
    }
}

/// How a layout shows a view in one of its slots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shown<'a> {
    /// In its hole, placed so.
    Hole(&'a Placed),
    /// As the ghost.
    Ghost(&'a Ghost),
}

impl Layout {
    /// The blur over the holes, if any: only a radius above 0 blurs.
    pub fn blurred(&self) -> Option<f64> {
        (self.blur > 0.0).then_some(self.blur)
    }

    /// How the layout shows `slot`'s view there, if it does: a hole where
    /// the view is listed first — a view listed twice is placed there — and
    /// the ghost if the view is the ghost's.
    pub fn shows(&self, slot: Slot) -> Option<Shown<'_>> {
        match slot {
            Slot::Hole(view) => self
                .shown
                .iter()
                .find(|placed| placed.view == view)
                .map(Shown::Hole),
            Slot::Ghost(view) => self
                .ghost
                .as_ref()
                .filter(|ghost| ghost.view == view)
                .map(Shown::Ghost),
        }
    }

    /// Every slot the layout [`shows`](Layout::shows) a view in: each listed
    /// view's hole, and the ghost's — a view need not be listed to be
    /// dragged.
    pub fn slots(&self) -> BTreeSet<Slot> {
        let holes = self.shown.iter().map(|placed| Slot::Hole(placed.view));
        let ghost = self.ghost.map(|ghost| Slot::Ghost(ghost.view));
        holes
            .chain(ghost)
            .filter(|&slot| self.shows(slot).is_some())
            .collect()
    }
}

#[cfg(test)]
mod tests;
