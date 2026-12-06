//! Where the page shows terminals: the layout it sends whenever a terminal's
//! hole moves, resizes, shows or hides — one whole snapshot per epoch.

use std::collections::BTreeMap;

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

/// One shown view: its hole and, when something crops it (a scroller), the
/// part of it that shows.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Placed {
    pub view: ViewId,
    pub rect: CssRect,
    pub clip: Option<CssRect>,
}

/// Every shown view at one epoch. A view not listed is hidden: visibility is
/// membership, so a layout that is skipped loses nothing. A view listed twice
/// counts once, as first listed.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Layout {
    pub epoch: Epoch,
    pub shown: Vec<Placed>,
}

impl Layout {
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
