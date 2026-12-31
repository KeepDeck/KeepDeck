//! A team's shape reconciled with its members: who left goes, who came
//! stands where the newcomer's rule puts it. The machine writes the shape
//! it gives; the frame and the first size read the same shape on the fly,
//! from the same function, so a tile seen before the write is the tile
//! written.
//!
//! The rules it holds:
//!
//! - ONLY THE PERSON'S ARRANGEMENT IS RECONCILED. The even grid holds no
//!   places, and a row this build cannot read is kept as it was.
//! - WHO LEFT GOES FIRST. Its leaf goes, and its group closes up by the
//!   weights of the parts that stay; its own weight is thrown away.
//! - STANDARD FOCUS REFLOWS with the same builder as the Focus command. The
//!   surviving panes keep their order and each arrival follows its anchor.
//!   A marked place left alone also returns to standard Focus.
//! - NEWCOMERS STAND ONE AT A TIME, IN THE DECK'S ORDER, each by the rule
//!   below, so a batch stands as one by one would.
//! - OTHERWISE, FEWER THAN TWO PLACES, OR THE EVEN GRID AGAIN, IS THE EVEN
//!   GRID. Judged after the leaving and after each newcomer.
//! - ONE PLACE IS HELD: Focus's, whoever stands there, or, in an arrangement
//!   with none, the lead's. No newcomer changes it.
//! - A NEWCOMER STANDS AFTER THE NEWEST. Its anchor is the newest member
//!   that is not held — panes are numbered as they come, so the greatest —
//!   or, for a fork, its source, when the source has a place and is not
//!   held. With the held place anywhere in the anchor's group, the newcomer
//!   halves the anchor's tile, the other way from the group; otherwise it
//!   stands in the group right after the anchor, weighing as the anchor
//!   does.
//! - A NEWCOMER MAKES NO TILE TOO SMALL. Judged at the reference, every
//!   member on a tile: when the newcomer's tile, or a tile its standing
//!   shrank, holds fewer than 20 columns or 2 rows, the newcomer halves the
//!   largest tile but the held one instead — by its cells, the first of equals
//!   in the tree's order — the other way from its group. A fork stays by
//!   its source. With no chrome or no cell to judge by, the rule above
//!   alone; the place is written once and never judged again.
//! - WHERE HALVING MAKES A TILE TOO SMALL TOO, A LINE OF ITS OWN MAY LEAVE
//!   MORE ROOM. The newcomer stands on a new line right after the anchor's
//!   group, weighing as that group does, unless the smallest of
//!   the tiles that changes — its own, and those it shrinks — would then hold
//!   fewer cells than with the largest halved. No line is added in a
//!   group with the held place in it.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use keepdeck_lifecycle_api::PaneId;
use keepdeck_terminal_api::Grid;

use super::even::is_even;
use super::lead::{lead_others, standard_focus};
use super::shape::{Shape, Side, Tree};
use super::tile::{grids_at_reference, Reference3};

/// Fewer columns or rows than these at the reference is a tile too small
/// for a newcomer to make.
const SMALLEST: Grid = Grid { cols: 20, rows: 2 };

/// A member of a team as its shape is reconciled with: its `pane`, and
/// whether it is the team's `lead`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub pane: PaneId,
    pub lead: bool,
}

/// `shape` reconciled with the team's `members`, in the deck's order: the
/// leaves of those who left gone, then each newcomer standing by the rule —
/// a fork after its source, as `arrivals` holds it (newcomer → source) —
/// judged at the reference `at`, when there is a chrome and a cell to judge
/// by.
pub fn reconcile(
    shape: &Shape,
    members: &[Member],
    arrivals: &BTreeMap<PaneId, PaneId>,
    at: Option<&Reference3>,
) -> Shape {
    let Shape::Custom(tree) = shape else {
        return shape.clone();
    };
    let panes: Vec<PaneId> = members.iter().map(|member| member.pane).collect();
    let Some(mut kept) = tree.keep(&|pane| panes.contains(&pane)) else {
        return Shape::Even;
    };
    if settles(&kept, &panes) {
        return Shape::Even;
    }
    let mut places = kept.places();
    if places.len() == panes.len() && kept == *tree {
        return Shape::Custom(kept);
    }

    // Test the original tree: pruning a row can make a standard layout look
    // custom, or erase the only evidence of a user's adjustment.
    let focused = match kept {
        Tree::Leaf {
            pane,
            focused: true,
        } => Some(pane),
        _ => standard_focus(tree).filter(|pane| panes.contains(pane)),
    };
    if let Some(focused) = focused {
        for &pane in &panes {
            if !places.contains(&pane) {
                let after = anchor(&places, &|p| p == focused, arrivals.get(&pane))
                    .expect("the focused pane has a place");
                places.insert(after.index + 1, pane);
            }
        }
        return Shape::Custom(lead_others(focused, &places));
    }

    for member in members {
        if kept.places().contains(&member.pane) {
            continue;
        }
        kept = stand(&kept, member.pane, members, arrivals, at);
        if settles(&kept, &panes) {
            return Shape::Even;
        }
    }
    Shape::Custom(kept)
}

/// Whether `tree` is no arrangement of its own: a lone unmarked place, or
/// the even grid of the members it holds places for, in the deck's order `panes`.
fn settles(tree: &Tree, panes: &[PaneId]) -> bool {
    let places = tree.places();
    if places.len() < 2 {
        return tree.focus().is_none();
    }
    let held: Vec<PaneId> = panes
        .iter()
        .copied()
        .filter(|pane| places.contains(pane))
        .collect();
    is_even(tree, &held)
}

/// `tree` with the newcomer `pane` standing by the rule.
fn stand(
    tree: &Tree,
    pane: PaneId,
    members: &[Member],
    arrivals: &BTreeMap<PaneId, PaneId>,
    at: Option<&Reference3>,
) -> Tree {
    let focus = tree.focus();
    let held = |place: PaneId| match focus {
        Some(focused) => place == focused,
        None => members
            .iter()
            .any(|member| member.pane == place && member.lead),
    };
    let places = tree.places();
    let Some(after) = anchor(&places, &held, arrivals.get(&pane)) else {
        return tree.clone();
    };
    let anchor = places[after.index];
    let mut stood = tree.clone();
    let halves = tree
        .group_of(anchor)
        .is_some_and(|group| group.places().into_iter().any(held));
    if halves {
        stood.halve(anchor, pane);
    } else {
        stood.stand_beside(anchor, pane, Side::After);
    }
    // A fork stays by its source; with nothing to judge by, the rule stands.
    let (false, Some(at)) = (after.fork, at) else {
        return stood;
    };
    let before = grids_at_reference(at, &Shape::Custom(tree.clone()), &places);
    if !too_small(at, &before, &stood, pane) {
        return stood;
    }
    let Some(largest) = largest(&before, &places, &held) else {
        return stood;
    };
    let mut halved = tree.clone();
    halved.halve(largest, pane);
    let lined = tree
        .group_around(anchor)
        .is_some_and(|around| !around.places().into_iter().any(held));
    if !lined || !too_small(at, &before, &halved, pane) {
        return halved;
    }
    let mut own_line = tree.clone();
    own_line.stand_after_group(anchor, pane);
    if smallest(at, &before, &own_line, pane) < smallest(at, &before, &halved, pane) {
        return halved;
    }
    own_line
}

/// The cells of the smallest tile the newcomer `pane` changes in `stood`.
fn smallest(
    at: &Reference3,
    before: &BTreeMap<PaneId, Grid>,
    stood: &Tree,
    pane: PaneId,
) -> Option<u32> {
    let changed = changed(at, before, stood, pane);
    changed.into_iter().map(cells).min()
}

/// How many cells `grid` holds.
fn cells(grid: Grid) -> u32 {
    u32::from(grid.cols) * u32::from(grid.rows)
}

/// The place a newcomer follows, and whether its fork source holds it there.
struct Anchor {
    index: usize,
    fork: bool,
}

fn anchor(
    places: &[PaneId],
    held: &impl Fn(PaneId) -> bool,
    source: Option<&PaneId>,
) -> Option<Anchor> {
    if let Some(index) = source
        .copied()
        .filter(|&pane| !held(pane))
        .and_then(|source| places.iter().position(|&pane| pane == source))
    {
        return Some(Anchor { index, fork: true });
    }
    // Prefer the newest unprotected pane. If all are held, take the newest.
    let (index, _) = places
        .iter()
        .copied()
        .enumerate()
        .max_by_key(|&(_, pane)| (!held(pane), pane))?;
    Some(Anchor { index, fork: false })
}

/// Whether `stood`, the tree with the newcomer `pane` standing, holds a
/// tile too small at the reference `at` among those the newcomer changes.
fn too_small(at: &Reference3, before: &BTreeMap<PaneId, Grid>, stood: &Tree, pane: PaneId) -> bool {
    changed(at, before, stood, pane).into_iter().any(is_small)
}

/// The grids at the reference `at` of the tiles the newcomer `pane` changes
/// in `stood`, the tree with it standing: its own, and each whose grid is
/// smaller than it was `before`.
fn changed(
    at: &Reference3,
    before: &BTreeMap<PaneId, Grid>,
    stood: &Tree,
    pane: PaneId,
) -> Vec<Grid> {
    let after = grids_at_reference(at, &Shape::Custom(stood.clone()), &stood.places());
    let shrank = |place: &PaneId, grid: &Grid| {
        before
            .get(place)
            .is_some_and(|was| grid.cols < was.cols || grid.rows < was.rows)
    };
    after
        .into_iter()
        .filter(|(place, grid)| *place == pane || shrank(place, grid))
        .map(|(_, grid)| grid)
        .collect()
}

/// Whether a tile of `grid` at the reference is smaller than [`SMALLEST`]
/// in its columns or its rows.
fn is_small(grid: Grid) -> bool {
    grid.cols < SMALLEST.cols || grid.rows < SMALLEST.rows
}

/// The largest tile of `places` but the `held` one, by its cells in `grids` —
/// the first of equals in the order of `places`.
fn largest(
    grids: &BTreeMap<PaneId, Grid>,
    places: &[PaneId],
    held: &impl Fn(PaneId) -> bool,
) -> Option<PaneId> {
    let cells = |place: &PaneId| grids.get(place).copied().map_or(0, cells);
    let mut largest: Option<PaneId> = None;
    for place in places.iter().filter(|&&place| !held(place)) {
        if largest.is_none_or(|best| cells(place) > cells(&best)) {
            largest = Some(*place);
        }
    }
    largest
}
