//! A tile's first size: the grid its terminal is started in, counted from
//! the very inputs its view is counted from once the page lays it out — the
//! hole the frame lays for it, the stage's area and the display's cell — so
//! its program hears no size from its first layout. And the grids of a
//! team's tiles at the reference, which its arrangement is judged in.
//!
//! The rules it holds:
//!
//! - THE FIRST SIZE WAITS FOR ITS FACTS. A window not settled, no stage
//!   measured, a measure taken in another window than the one settled now,
//!   no cell, the teams' shapes not read, no chrome: each is a fact the size
//!   is not yet known without, told as its code, in that order. None is
//!   ever guessed.
//! - THE TILE IS COUNTED IN ITS TEAM'S SHAPE, as the arrangement reconciles
//!   it with the members asked — the frame the page lays it in.
//! - THE MEASURE IS THE SETTLED WINDOW'S. The stage's area counts only as
//!   measured while the page's shell stood in the view of the window settled
//!   now (its `n`): measured in another, or in none, the area may still
//!   move with no real change of the tile.
//! - THE TILE IS COUNTED WHERE IT IS FIRST SHOWN. A tile on the team's view
//!   now is counted there. One behind the member shown alone, or hidden, is
//!   counted in the view without one shown alone where it stands in its own
//!   place: only it comes back from the hidden, the others stay there.
//! - THE DOCK'S COLUMN IS ALL THAT DIFFERS. Every workspace lies on one
//!   stage, and only the docked panel's column tells one's area from
//!   another's: with the same column the area measured stands as it is, to
//!   the bit; without it, it gains the column's width; with it, gives it up.
//! - A TILE TOO SMALL FOR A CELL STILL STARTS. Its size is the grid the count
//!   answers for it: one cell on an axis no whole cell fits.
//! - THE REFERENCE IS THE LEAST WINDOW'S STAGE. A team's arrangement is
//!   judged at the stage of the reference window: the window less the
//!   strip's column on its left and the deck's bar above — no dock's
//!   column, no tray's row — every member on a tile, the hidden ones too.
//! - ONE COUNT. A tile's cells are counted one way, the first size's and the
//!   reference's alike: the hole the frame lays, at the stage's area, with
//!   the display's cell.

#[cfg(test)]
pub(crate) mod tests;

use std::collections::BTreeMap;

use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal_api::{cells_in, CellFacts, Grid, StageArea};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::chrome::{Chrome, Reference};
use super::frame::{lay, shown, StageView};
use super::machine::State;
use super::shape::Shape;

/// The stage as the page measured it: its `area`, the settled window the
/// shell stood in the view of while it was measured (`n`) — none when it
/// stood in none — and whether the docked panel's column stood beside it
/// (`dock`).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct StageMeasure {
    pub area: StageArea,
    pub n: Option<u32>,
    pub dock: bool,
}

/// What a tile's first size is asked for: the `pane`, its `team` with its
/// `members` in the deck's order and the `view` the stage shows them in, the
/// stage as last measured, if it was (`stage`), and whether the docked
/// panel's column stands in the team's workspace (`dock`).
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct TileAsk {
    pub team: TeamId,
    pub pane: PaneId,
    pub members: Vec<PaneId>,
    pub view: StageView,
    pub stage: Option<StageMeasure>,
    pub dock: bool,
}

/// The fact a first size is not yet known without.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Missing {
    /// The window is not settled, or the stage was measured in no view of
    /// the window settled now.
    Window,
    /// The stage was never measured.
    Area,
    /// The display has not told the cell.
    Cell,
    /// The arrangement has not read the teams' shapes.
    Shapes,
    /// The page has not fed its chrome.
    Chrome,
}

/// A tile's first size: its `grid`, or the fact it is not yet known
/// without.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum FirstSize {
    Ready { grid: Grid },
    NotYet { missing: Missing },
}

/// Why no first size is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum TileRefusal {
    /// The pane asked for is none of the team's members: it has no tile.
    NotAMember,
}

/// The first size of the tile `ask` names, with the window settled for the
/// `settled`-th time, if it is, and the arrangement's `state` — its chrome,
/// its cell and the team's shape, once it holds them: the cells of its hole,
/// as the frame of the view it is first shown in lays it in the team's
/// shape, at the stage's area of its workspace.
pub fn first_size(
    ask: &TileAsk,
    settled: Option<u32>,
    state: &State,
) -> Result<FirstSize, TileRefusal> {
    if !ask.members.contains(&ask.pane) {
        return Err(TileRefusal::NotAMember);
    }
    let not_yet = |missing| Ok(FirstSize::NotYet { missing });
    let Some(n) = settled else {
        return not_yet(Missing::Window);
    };
    let Some(measure) = &ask.stage else {
        return not_yet(Missing::Area);
    };
    if measure.n != Some(n) {
        return not_yet(Missing::Window);
    }
    let Some(cell) = &state.cell else {
        return not_yet(Missing::Cell);
    };
    if !state.read() {
        return not_yet(Missing::Shapes);
    }
    let Some(chrome) = &state.chrome else {
        return not_yet(Missing::Chrome);
    };
    let first = first_view(&ask.members, &ask.view, ask.pane);
    let area = stage_of(measure, ask.dock, chrome);
    let shape = state.shape_of(&ask.team, &ask.members);
    // A member stands on the frame of the view it is first shown in.
    grids(chrome, &ask.members, &first, &shape, &area, cell)
        .into_iter()
        .find(|(pane, _)| *pane == ask.pane)
        .map(|(_, grid)| FirstSize::Ready { grid })
        .ok_or(TileRefusal::NotAMember)
}

/// What a team's arrangement is judged in: the `reference` window, the
/// page's `chrome` and the display's `cell` — the three facts the
/// arrangement holds, so nothing of the page's stage is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reference3 {
    pub reference: Reference,
    pub chrome: Chrome,
    pub cell: CellFacts,
}

impl Reference3 {
    /// The reference stage: the reference window less the strip's column
    /// on its left and the deck's bar above it.
    pub fn stage(&self) -> StageArea {
        StageArea {
            width: self.reference.width - self.chrome.strip,
            height: self.reference.height - self.chrome.bar,
        }
    }
}

/// The grid of each tile of the team of `members` arranged in `shape`, at
/// the reference stage `at` holds: every member on a tile, none hidden and
/// none shown alone, no dock's column beside the stage.
pub fn grids_at_reference(
    at: &Reference3,
    shape: &Shape,
    members: &[PaneId],
) -> BTreeMap<PaneId, Grid> {
    let every = StageView {
        hidden: Vec::new(),
        maximized: None,
    };
    grids(&at.chrome, members, &every, shape, &at.stage(), &at.cell)
        .into_iter()
        .collect()
}

/// The grid of each tile of the team of `members` shown in `view` and
/// arranged in `shape`, in the deck's order: its hole in the frame laid
/// with `chrome`, counted at the stage's `area` with the display's `cell`.
fn grids(
    chrome: &Chrome,
    members: &[PaneId],
    view: &StageView,
    shape: &Shape,
    area: &StageArea,
    cell: &CellFacts,
) -> Vec<(PaneId, Grid)> {
    lay(chrome, members, view, shape)
        .tiles
        .iter()
        .map(|tile| (tile.pane, cells_in(&tile.hole, area, cell).grid))
        .collect()
}

/// The stage's area of a workspace whose docked panel's column stands
/// beside it or not (`dock`), from the `measure` of the stage: as measured,
/// to the bit, with the same column; the column's width, as `chrome` holds
/// it, more without it, less with it.
pub fn stage_of(measure: &StageMeasure, dock: bool, chrome: &Chrome) -> StageArea {
    let area = measure.area;
    let width = match (measure.dock, dock) {
        (true, false) => area.width + chrome.dock,
        (false, true) => area.width - chrome.dock,
        (true, true) | (false, false) => return area,
    };
    StageArea { width, ..area }
}

/// The view `pane` is first shown in: the view `now` of the team of
/// `members` when it shows the pane; otherwise the view with no member
/// shown alone and the pane no longer hidden.
fn first_view(members: &[PaneId], now: &StageView, pane: PaneId) -> StageView {
    if shown(members, now).contains(&pane) {
        return now.clone();
    }
    StageView {
        hidden: now
            .hidden
            .iter()
            .copied()
            .filter(|&hidden| hidden != pane)
            .collect(),
        maximized: None,
    }
}
