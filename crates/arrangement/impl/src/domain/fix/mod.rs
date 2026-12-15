//! A team's first arrangement: at the person's first gesture, before the
//! gesture applies, the picture the person sees is fixed as a tree.
//!
//! The rules it holds:
//!
//! - THE PICTURE SEEN IS FIXED FIRST. The members shown stand as the even
//!   grid shows them.
//! - A MEMBER HIDDEN THEN KEEPS A PLACE. Each, in the deck's order, stands
//!   right after the member before it in the deck, in that member's group,
//!   weighing as it does — and so comes back beside its old slot. One with
//!   no member before it stands before the first place.

#[cfg(test)]
mod tests;

use keepdeck_lifecycle_api::PaneId;

use super::even::even_tree;
use super::shape::{Side, Tree};

/// The tree the team of `members`, in the deck's order, stands in at its
/// first gesture, the members `shown` on the tiles: the even grid of the
/// members shown, and each member hidden placed after the member before it
/// in the deck. None for fewer than two members: one tile is no
/// arrangement.
pub fn fix(members: &[PaneId], shown: &[PaneId]) -> Option<Tree> {
    if members.len() < 2 {
        return None;
    }
    let seen: Vec<PaneId> = members
        .iter()
        .copied()
        .filter(|pane| shown.contains(pane))
        .collect();
    let mut tree = match seen.as_slice() {
        [] => None,
        [one] => Some(Tree::Leaf { pane: *one }),
        _ => even_tree(&seen),
    };
    for (at, &pane) in members.iter().enumerate() {
        if seen.contains(&pane) {
            continue;
        }
        let Some(mut placed) = tree else {
            tree = Some(Tree::Leaf { pane });
            continue;
        };
        match at.checked_sub(1) {
            Some(before) => placed.stand_beside(members[before], pane, Side::After),
            None => {
                if let Some(&first) = placed.places().first() {
                    placed.stand_beside(first, pane, Side::Before);
                }
            }
        }
        tree = Some(placed);
    }
    tree
}
