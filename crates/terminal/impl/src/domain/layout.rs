//! Where the page shows terminals: the layout it sends whenever a terminal's
//! hole moves, resizes, shows or hides, or the dragged pane moves — one whole
//! snapshot per epoch — and which terminal each view shows.

use std::collections::{BTreeMap, BTreeSet};

use keepdeck_lifecycle_api::SessionId;
use serde::Deserialize;
use ts_rs::TS;

use super::terminal::Grid;

/// A terminal view, as the page names it: one pane on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, TS)]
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
}

/// One shown view, as the page's layout sends it: the terminal it shows,
/// and its size in cells, which the page measures from its hole — the
/// geometry facts a view's terminal is sized by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct ViewTerminal {
    pub view: ViewId,
    pub session: SessionId,
    pub cols: u16,
    pub rows: u16,
}

impl ViewTerminal {
    /// The size the view's terminal is to have.
    pub fn grid(&self) -> Grid {
        Grid {
            cols: self.cols,
            rows: self.rows,
        }
    }
}

/// Which terminal each view shows: the one the page's layout of its
/// terminals listed it with — where a view listed twice is listed first —
/// until a later layout lists it with another, its terminal is forgotten,
/// or a new page life starts. A view no layout lists any more keeps its
/// terminal: hidden, it is still that terminal's. Only the terminal a view
/// is routed to shows anything in it, or lets it go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Routes {
    by_view: BTreeMap<ViewId, SessionId>,
}

impl Routes {
    /// The views `listed` routed to their terminals, each to the one it is
    /// listed with first; the views not listed keep theirs. Returns each
    /// terminal's listed views in order, with the size each is to show,
    /// none listed twice: what each terminal's views are laid out as.
    pub fn lay(&mut self, listed: &[ViewTerminal]) -> BTreeMap<SessionId, Vec<(ViewId, Grid)>> {
        let mut laid: BTreeMap<SessionId, Vec<(ViewId, Grid)>> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for view in listed.iter().filter(|view| seen.insert(view.view)) {
            self.by_view.insert(view.view, view.session);
            laid.entry(view.session)
                .or_default()
                .push((view.view, view.grid()));
        }
        laid
    }

    /// `session`'s terminal is gone: no view is routed to it any more.
    pub fn forget(&mut self, session: SessionId) {
        self.by_view.retain(|_, routed| *routed != session);
    }

    /// A new page life: its views are its own, and none is routed yet.
    pub fn clear(&mut self) {
        self.by_view.clear();
    }

    /// The terminal `view` shows, if it is routed.
    pub fn route(&self, view: ViewId) -> Option<SessionId> {
        self.by_view.get(&view).copied()
    }

    /// Whether `view` shows `session`'s terminal.
    pub fn routes(&self, view: ViewId, session: SessionId) -> bool {
        self.route(view) == Some(session)
    }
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
