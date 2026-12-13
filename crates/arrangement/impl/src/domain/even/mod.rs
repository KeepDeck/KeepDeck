//! The even grid: as square as the tiles allow, filled row by row — the
//! shape of a team nobody arranged, and the tree it is as a shape.
//!
//! The rules it holds:
//!
//! - THE EVEN GRID IS ROWS OF ⌈√n⌉ TILES, in the deck's order, the last row
//!   holding what is left, every tile of a row as wide as the others and
//!   every row as tall.
//! - A SHAPE THAT IS THE EVEN GRID IS NO SHAPE OF ITS OWN. It is judged
//!   against the even grid of every member it holds a place for, the
//!   hidden ones too: a member back from hiding in another slot than the
//!   even grid's keeps the shape a shape.

#[cfg(test)]
mod tests;

use keepdeck_lifecycle_api::PaneId;

use super::shape::{Axis, Part, Tree};

/// The even arrangement of `n` tiles, row by row: rows of ⌈√n⌉ tiles, the
/// last one holding what is left — each entry a row's tile count. No tiles,
/// no rows. How many tiles a team may have is the deck's rule, not this one.
pub fn rows(n: usize) -> Vec<usize> {
    let across = side(n);
    let mut rows = Vec::new();
    let mut left = n;
    while left > 0 {
        let row = left.min(across);
        rows.push(row);
        left -= row;
    }
    rows
}

/// ⌈√n⌉, in whole numbers: the least side whose square holds `n`.
fn side(n: usize) -> usize {
    let mut side = 0;
    while side * side < n {
        side += 1;
    }
    side
}

/// The even grid of `members`, in the deck's order, as a tree: one row is a
/// split across of their leaves; more are a split down of the rows, a row
/// of one being its leaf. Every weight is 1. None for fewer than two
/// members: one tile is no arrangement.
pub fn even_tree(members: &[PaneId]) -> Option<Tree> {
    if members.len() < 2 {
        return None;
    }
    let part = |tree| Part { weight: 1.0, tree };
    let mut rest = members;
    let mut lines: Vec<Tree> = rows(members.len())
        .into_iter()
        .map(|k| {
            let (row, after) = rest.split_at(k);
            rest = after;
            match row {
                [pane] => Tree::Leaf { pane: *pane },
                _ => Tree::Split {
                    axis: Axis::Across,
                    parts: row.iter().map(|&pane| part(Tree::Leaf { pane })).collect(),
                },
            }
        })
        .collect();
    if lines.len() == 1 {
        return lines.pop();
    }
    Some(Tree::Split {
        axis: Axis::Down,
        parts: lines.into_iter().map(part).collect(),
    })
}

/// Whether `tree` is the even grid of `members` — every member it holds a
/// place for, the hidden ones too, in the deck's order: its normal form
/// stands as [`even_tree`] does, split for split and leaf for leaf, and the
/// parts of every split weigh the same.
pub fn is_even(tree: &Tree, members: &[PaneId]) -> bool {
    match (tree.normal(), even_tree(members)) {
        (Some(tree), Some(even)) => alike(&tree, &even),
        _ => false,
    }
}

/// Whether `tree` stands as `even` does — the same splits along the same
/// axes, the same leaves in the same places — its parts weighing the same
/// in each split.
fn alike(tree: &Tree, even: &Tree) -> bool {
    match (tree, even) {
        (Tree::Leaf { pane }, Tree::Leaf { pane: want }) => pane == want,
        (
            Tree::Split { axis, parts },
            Tree::Split {
                axis: want,
                parts: wanted,
            },
        ) => {
            axis == want
                && parts.len() == wanted.len()
                && parts.iter().all(|part| part.weight == parts[0].weight)
                && parts
                    .iter()
                    .zip(wanted)
                    .all(|(part, want)| alike(&part.tree, &want.tree))
        }
        _ => false,
    }
}
