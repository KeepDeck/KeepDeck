//! Where the page shows terminals: the layout it sends whenever a terminal's
//! hole moves, resizes, shows or hides, or the dragged pane moves — one whole
//! snapshot per epoch.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

/// A terminal view, as the page names it: one pane on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct ViewId(pub u64);

/// The page's count of its layouts: each layout has a newer epoch than the
/// last, within one page life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct Epoch(pub u64);

/// A rect in CSS px from the viewport's top-left.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct CssRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One shown view: its hole; when something crops it, the part of it that
/// shows — a scroller's viewport, or the stage's visible part while a
/// floating dock covers the stage's right side (the stage is cut under the
/// dock, so no stage pane shows through the dock's own terminal); and how
/// much the page blurs what lies over it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Placed {
    pub view: ViewId,
    pub rect: CssRect,
    pub clip: Option<CssRect>,
    /// The radius, in CSS px, of the blur the page puts over the hole (a
    /// dialog's or a peek's scrim, `backdrop-filter: blur()`); 0 is sharp. A
    /// layout written without it reads 0.
    #[serde(default)]
    pub blur: f64,
}

impl Placed {
    /// The blur over the hole, if any: only a radius above 0 blurs.
    pub fn blurred(&self) -> Option<f64> {
        (self.blur > 0.0).then_some(self.blur)
    }
}

/// The pane being dragged, shown live above the page at `rect` (its content
/// scaled to fit, its aspect kept), `opacity` opaque.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Ghost {
    pub view: ViewId,
    pub rect: CssRect,
    pub opacity: f64,
}

/// Every shown view at one epoch. A view not listed is hidden: visibility is
/// membership, so a layout that is skipped loses nothing. A view listed twice
/// counts once, as first listed.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Layout {
    pub epoch: Epoch,
    pub shown: Vec<Placed>,
    /// A view shown above the page too, following the pointer; none while
    /// nothing is dragged. A layout written without it has none, as serde
    /// reads a missing `Option`.
    pub ghost: Option<Ghost>,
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

impl Layout {
    /// Every slot the layout shows a view in: each listed view's hole, and
    /// the ghost's — a view need not be listed to be dragged.
    pub fn slots(&self) -> BTreeSet<Slot> {
        let holes = self.shown.iter().map(|placed| Slot::Hole(placed.view));
        let ghost = self.ghost.map(|ghost| Slot::Ghost(ghost.view));
        holes.chain(ghost).collect()
    }

    /// Each listed view's place: a view listed twice is placed where it is
    /// listed first.
    pub fn places(&self) -> BTreeMap<ViewId, &Placed> {
        let mut places = BTreeMap::new();
        for placed in &self.shown {
            places.entry(placed.view).or_insert(placed);
        }
        places
    }
}

#[cfg(test)]
mod tests;
