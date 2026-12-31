//! A team's shape: the even grid, which is kept as nothing; the arrangement
//! the person made, a tree of splits whose leaves are the team's panes; or a
//! row another build wrote that this one cannot read, kept as it was.
//!
//! The rules it holds:
//!
//! - A SPLIT HAS TWO PARTS OR MORE. A split of one part is that part: the
//!   normal form drops it, and the weight the split had among its siblings
//!   is the part's there. The only other arithmetic over the weights is a
//!   tile split along its group (below) and a divider's gesture's — weight
//!   moved between two neighbours, a split evened out — which [`gesture`]
//!   holds.
//! - A WEIGHT IS A SHARE AGAINST ITS SIBLINGS, NOT A FRACTION: positive and
//!   finite, any size.
//! - A TILE SPLIT ALONG ITS GROUP SHARES ITS WEIGHT. A pane that joins a
//!   tile along the axis of the tile's group takes half its weight, the
//!   tile keeping the other half; the other way, the tile's leaf becomes
//!   the two, equal, at its weight.
//! - A PANE STANDS IN ONE PLACE. A tree that names a pane twice, holds a
//!   split of fewer than two parts, or a weight that is no positive finite
//!   number is no shape: whoever reads one takes it as unreadable.
//! - FOCUS MARKS A PLACE, NOT A PANE. The leaf Focus lays its pane on keeps
//!   the mark whoever stands there: two panes that trade places leave it
//!   where it was. It goes with its leaf — its pane gone, or moved beside
//!   another — and when its tile is split in two. A mark lays nothing: the
//!   same tree without it stands in the same places.
//!
//! [`gesture`]: super::gesture

#[cfg(test)]
pub(crate) mod tests;

use std::collections::BTreeSet;

use keepdeck_lifecycle_api::PaneId;
use serde::Serialize;
use ts_rs::TS;

/// How a split lays its parts: `Across` — left to right, side by side;
/// `Down` — top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Axis {
    Across,
    Down,
}

impl Axis {
    /// The other way: the one a tile halved in its group is split along.
    pub fn other(self) -> Axis {
        match self {
            Axis::Across => Axis::Down,
            Axis::Down => Axis::Across,
        }
    }
}

/// A team's arrangement: a pane's tile (`Leaf`) — `focused`, when Focus laid
/// its pane there — or its space split along `axis` into `parts`, each its
/// share by its weight.
#[derive(Clone, Debug, PartialEq)]
pub enum Tree {
    Leaf { pane: PaneId, focused: bool },
    Split { axis: Axis, parts: Vec<Part> },
}

/// One part of a split: its `tree`, and its `weight` — its share of the
/// split against its siblings'.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub weight: f64,
    pub tree: Tree,
}

/// A team's row another build wrote, which this one cannot read: its text
/// as it was, so it is written back as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept(pub String);

/// A team's shape: the even grid (`Even`); the arrangement the person made
/// (`Custom`); or a row this build cannot read (`Unreadable`), which lays
/// as the even grid and is kept.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Even,
    Custom(Tree),
    Unreadable(Kept),
}

/// What changed a team's shape: the even grid chosen, lead + others around
/// `lead`, a divider or a corner dragged or double-clicked (`Resized`), or
/// the tile of `pane` moved by its header — beside another (`Moved`), or
/// trading places with it (`Swapped`). A resize of standard Focus keeps its
/// original pane order in the Undo step while its target follows the roster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    EvenGrid,
    LeadOthers { lead: PaneId },
    Resized,
    ResizedFocus { original: Vec<PaneId> },
    Moved { pane: PaneId },
    Swapped { pane: PaneId },
}

/// What Undo takes back: a team's shape `before` a change, and what the
/// change was (`by`); or the members a gesture `Minimized`.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Shape { before: Shape, by: Change },
    Minimized(Vec<PaneId>),
}

/// Which side of a pane in its group another stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Before,
    After,
}

impl Tree {
    /// `pane`'s tile, not Focus's.
    pub fn leaf(pane: PaneId) -> Tree {
        Tree::Leaf {
            pane,
            focused: false,
        }
    }

    /// The pane that stands where Focus laid one, if a place is marked so.
    pub(crate) fn focus(&self) -> Option<PaneId> {
        match self {
            Tree::Leaf { pane, focused } => focused.then_some(*pane),
            Tree::Split { parts, .. } => parts.iter().find_map(|part| part.tree.focus()),
        }
    }

    /// `rows` as a tree: a row is a split across of its panes, a row of one
    /// its leaf; more rows than one are a split down of them. Every weight
    /// is 1. None with no panes.
    pub(crate) fn of_rows<'a>(rows: impl Iterator<Item = &'a [PaneId]>) -> Option<Tree> {
        let lines = rows.filter_map(|row| {
            let tiles = row.iter().copied().map(Tree::leaf);
            Tree::evenly(Axis::Across, tiles)
        });
        Tree::evenly(Axis::Down, lines)
    }

    /// `trees` split along `axis`, each weighing 1: one alone is itself,
    /// and none is nothing.
    fn evenly(axis: Axis, trees: impl Iterator<Item = Tree>) -> Option<Tree> {
        let parts = trees.map(|tree| Part { weight: 1.0, tree }).collect();
        Tree::Split { axis, parts }.normal()
    }

    /// The panes on the tree's leaves, in the order it is walked: each
    /// split's parts in their order, depth first.
    pub fn places(&self) -> Vec<PaneId> {
        let mut places = Vec::new();
        self.walk(&mut places);
        places
    }

    fn walk(&self, places: &mut Vec<PaneId>) {
        match self {
            Tree::Leaf { pane, .. } => places.push(*pane),
            Tree::Split { parts, .. } => {
                for part in parts {
                    part.tree.walk(places);
                }
            }
        }
    }

    /// Whether the tree is a shape: every split of two parts or more, every
    /// weight positive and finite, no pane in two places.
    pub fn valid(&self) -> bool {
        let mut seen = BTreeSet::new();
        self.well_formed() && self.places().into_iter().all(|pane| seen.insert(pane))
    }

    fn well_formed(&self) -> bool {
        match self {
            Tree::Leaf { .. } => true,
            Tree::Split { parts, .. } => {
                parts.len() >= 2
                    && parts.iter().all(|part| {
                        part.weight.is_finite() && part.weight > 0.0 && part.tree.well_formed()
                    })
            }
        }
    }

    /// The tree in its normal form: a split of one part is that part, a
    /// split of none is nothing — none when nothing is left.
    pub fn normal(&self) -> Option<Tree> {
        self.keep(&|_| true)
    }

    /// The tree with only the leaves of the panes `keeps` holds to, in its
    /// normal form: a group a leaf leaves closes up by the weights of the
    /// parts that stay, the leaf's own weight thrown away; a part with no
    /// leaf left goes; a split left with one part is that part. None when
    /// no leaf stays.
    pub fn keep<F: Fn(PaneId) -> bool>(&self, keeps: &F) -> Option<Tree> {
        match self {
            Tree::Leaf { pane, .. } => keeps(*pane).then(|| self.clone()),
            Tree::Split { axis, parts } => {
                let mut kept: Vec<Part> = parts
                    .iter()
                    .filter_map(|part| {
                        part.tree.keep(keeps).map(|tree| Part {
                            weight: part.weight,
                            tree,
                        })
                    })
                    .collect();
                match kept.len() {
                    0 => None,
                    1 => kept.pop().map(|part| part.tree),
                    _ => Some(Tree::Split {
                        axis: *axis,
                        parts: kept,
                    }),
                }
            }
        }
    }

    /// The split `pane`'s leaf is a part of — its group — or none: no leaf
    /// holds it, or it is the whole tree.
    pub(crate) fn group_of(&self, pane: PaneId) -> Option<&Tree> {
        let Tree::Split { parts, .. } = self else {
            return None;
        };
        if self.is_group_of(pane) {
            return Some(self);
        }
        parts.iter().find_map(|part| part.tree.group_of(pane))
    }

    /// The split `pane`'s group is a part of — or none: no leaf holds it, or
    /// its group is the whole tree.
    pub(crate) fn group_around(&self, pane: PaneId) -> Option<&Tree> {
        let Tree::Split { parts, .. } = self else {
            return None;
        };
        if parts.iter().any(|part| part.tree.is_group_of(pane)) {
            return Some(self);
        }
        parts.iter().find_map(|part| part.tree.group_around(pane))
    }

    /// Halve `target`'s tile with `pane`: its leaf becomes a split the
    /// other way from its group's — `target` first, the two equal — at the
    /// weight `target` had. A tree that is `target`'s leaf alone becomes the
    /// two side by side, as the even grid lays two. No leaf holds `target`:
    /// the tree stays as it is.
    pub(crate) fn halve(&mut self, target: PaneId, pane: PaneId) {
        // A lone leaf's halves stand across, as if its group went down.
        self.halve_in(target, pane, Axis::Down);
    }

    /// Whether `target`, a part of a split along `group`, was halved.
    fn halve_in(&mut self, target: PaneId, pane: PaneId, group: Axis) -> bool {
        match self {
            Tree::Leaf { pane: here, .. } if *here == target => {
                *self = pair(group.other(), target, pane);
                true
            }
            Tree::Leaf { .. } => false,
            Tree::Split { axis, parts } => {
                let axis = *axis;
                parts
                    .iter_mut()
                    .any(|part| part.tree.halve_in(target, pane, axis))
            }
        }
    }

    /// Stand `pane` in `anchor`'s group, on `side` of it, weighing as
    /// `anchor` does. A tree that is `anchor`'s leaf alone becomes the two
    /// side by side, as the even grid lays two. No leaf holds `anchor`: the
    /// tree stays as it is.
    pub(crate) fn stand_beside(&mut self, anchor: PaneId, pane: PaneId, side: Side) {
        if self.is_leaf_of(anchor) {
            let (first, second) = match side {
                Side::Before => (pane, anchor),
                Side::After => (anchor, pane),
            };
            *self = pair(Axis::Across, first, second);
            return;
        }
        self.beside_in(anchor, pane, side);
    }

    /// Whether `pane` was stood beside `anchor` in a split of this tree.
    fn beside_in(&mut self, anchor: PaneId, pane: PaneId, side: Side) -> bool {
        let Tree::Split { parts, .. } = self else {
            return false;
        };
        if let Some(at) = parts.iter().position(|part| part.tree.is_leaf_of(anchor)) {
            let weight = parts[at].weight;
            let at = match side {
                Side::Before => at,
                Side::After => at + 1,
            };
            let tree = Tree::leaf(pane);
            parts.insert(at, Part { weight, tree });
            return true;
        }
        parts
            .iter_mut()
            .any(|part| part.tree.beside_in(anchor, pane, side))
    }

    /// Stand `pane` on a line of its own, right after `anchor`'s group in
    /// the group around it, weighing as `anchor`'s group does. With no group
    /// around it, the tree stays as it is.
    pub(crate) fn stand_after_group(&mut self, anchor: PaneId, pane: PaneId) {
        let Tree::Split { parts, .. } = self else {
            return;
        };
        if let Some(at) = parts.iter().position(|part| part.tree.is_group_of(anchor)) {
            let weight = parts[at].weight;
            let tree = Tree::leaf(pane);
            parts.insert(at + 1, Part { weight, tree });
            return;
        }
        for part in parts {
            part.tree.stand_after_group(anchor, pane);
        }
    }

    /// Trade the places of `a` and `b`: each stands on the other's leaf,
    /// every weight and Focus's mark where they were. Both are to stand on leaves of the tree.
    pub(crate) fn swap(&mut self, a: PaneId, b: PaneId) {
        match self {
            Tree::Leaf { pane, .. } if *pane == a => *pane = b,
            Tree::Leaf { pane, .. } if *pane == b => *pane = a,
            Tree::Leaf { .. } => {}
            Tree::Split { parts, .. } => {
                for part in parts {
                    part.tree.swap(a, b);
                }
            }
        }
    }

    /// Split `target`'s tile along `axis` with `pane`, on `side` of it: in
    /// a group along `axis`, `target`'s weight is shared by the two, half
    /// each; in a group the other way, its leaf becomes the two along
    /// `axis`, equal, at the weight it had. A tree that is `target`'s leaf
    /// alone becomes the two along `axis`, equal. No leaf holds `target`:
    /// the tree stays as it is.
    pub(crate) fn split_with(&mut self, target: PaneId, pane: PaneId, axis: Axis, side: Side) {
        let two = match side {
            Side::Before => (pane, target),
            Side::After => (target, pane),
        };
        if self.is_leaf_of(target) {
            *self = pair(axis, two.0, two.1);
            return;
        }
        self.split_in(target, two, axis);
    }

    /// Whether `target`'s leaf in a split of this tree became the `two`.
    fn split_in(&mut self, target: PaneId, two: (PaneId, PaneId), axis: Axis) -> bool {
        let Tree::Split { axis: along, parts } = self else {
            return false;
        };
        if let Some(at) = parts.iter().position(|part| part.tree.is_leaf_of(target)) {
            if *along == axis {
                let weight = parts[at].weight / 2.0;
                let half = |pane| Part {
                    weight,
                    tree: Tree::leaf(pane),
                };
                parts.splice(at..=at, [half(two.0), half(two.1)]);
            } else {
                parts[at].tree = pair(axis, two.0, two.1);
            }
            return true;
        }
        parts
            .iter_mut()
            .any(|part| part.tree.split_in(target, two, axis))
    }

    /// Whether the tree is a split `pane`'s leaf is a part of.
    fn is_group_of(&self, pane: PaneId) -> bool {
        matches!(self, Tree::Split { parts, .. } if parts.iter().any(|part| part.tree.is_leaf_of(pane)))
    }

    pub(crate) fn is_leaf_of(&self, pane: PaneId) -> bool {
        matches!(self, Tree::Leaf { pane: here, .. } if *here == pane)
    }
}

/// The split along `axis` of `first` and `second`, equal.
fn pair(axis: Axis, first: PaneId, second: PaneId) -> Tree {
    let part = |pane| Part {
        weight: 1.0,
        tree: Tree::leaf(pane),
    };
    Tree::Split {
        axis,
        parts: vec![part(first), part(second)],
    }
}
