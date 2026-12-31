//! Focus puts one pane on the left and lays the others on the right.
//! The selected member leads this layout. The team lead is the default.
//!
//! The rules it holds:
//!
//! - THE TEAM LEAD IS THE FIRST MEMBER THE ROLES PUT AT THE HEAD, in the deck's
//!   order. A team with none has no lead.
//! - THE CHOSEN PANE STANDS AT THE LEFT, `LEAD_SHARE` OF THE WIDTH, wherever it is
//!   in the deck, and its place is marked as Focus's, so a newcomer leaves it
//!   whole ([`reconcile`]). The others take the rest in their given order — the hidden
//!   ones too: the shape holds their places. One other is its own leaf.
//! - THE OTHERS STAND IN ONE COLUMN, IN TWO PAST `COLUMN_MOST`, every row as
//!   tall as the next. Two columns fill row by row, and an odd last one takes
//!   its row whole. How many members a team may have is the deck's rule, not
//!   this one: every team of two or more is laid.
//!
//! [`reconcile`]: super::reconcile

#[cfg(test)]
mod tests;

use keepdeck_lifecycle_api::PaneId;

use super::reconcile::Member;
use super::shape::{Axis, Part, Tree};

/// The share of the width the lead stands in; the stack of the others takes
/// the rest.
pub const LEAD_SHARE: f64 = 0.6;

/// The most others one column holds: with more, a column in the least window
/// would leave each a line. Two columns there are 17 cells wide each, and
/// keep two lines each up to twelve others; with more, each has one.
const COLUMN_MOST: usize = 6;

/// The team's lead: its first member the roles put at the head, in the
/// deck's order — none, when the roles put none there.
pub fn lead_of(members: &[Member]) -> Option<PaneId> {
    members
        .iter()
        .find(|member| member.lead)
        .map(|member| member.pane)
}

/// `lead` at the left, [`LEAD_SHARE`] of the width, its place Focus's; the others of
/// `panes`, in their given order, at the right — in one column, or two past
/// [`COLUMN_MOST`]. With no others, the lead stands alone.
pub fn lead_others(lead: PaneId, panes: &[PaneId]) -> Tree {
    let part = |weight, tree| Part { weight, tree };
    let others: Vec<PaneId> = panes.iter().copied().filter(|&pane| pane != lead).collect();
    let columns = if others.len() > COLUMN_MOST { 2 } else { 1 };
    let lead = Tree::Leaf {
        pane: lead,
        focused: true,
    };
    let Some(others) = Tree::of_rows(others.chunks(columns)) else {
        return lead;
    };
    Tree::Split {
        axis: Axis::Across,
        parts: vec![part(LEAD_SHARE, lead), part(1.0 - LEAD_SHARE, others)],
    }
}

/// A marked place whose entire tree still matches Focus, including the weights.
pub(super) fn standard_focus(tree: &Tree) -> Option<PaneId> {
    let places = tree.places();
    surviving_focus(tree, &places, &places)
}

/// The marked pane if its remaining tree still matches what Focus laid over
/// the original places. A divider that left with a pane no longer counts.
pub(super) fn surviving_focus(
    tree: &Tree,
    original: &[PaneId],
    remaining: &[PaneId],
) -> Option<PaneId> {
    tree.focus()
        .filter(|&pane| matches_focus(tree, pane, original, remaining))
}

/// Whether a departure removes the last effect of a resize on the original
/// Focus panes. Panes that arrived after the gesture have no weight in this
/// comparison.
pub(super) fn resize_is_gone(tree: &Tree, original: &[PaneId], members: &[PaneId]) -> bool {
    if tree.places().iter().all(|pane| members.contains(pane)) {
        return false;
    }
    let Some(kept) = tree.keep(&|pane| original.contains(&pane) && members.contains(&pane)) else {
        return true;
    };
    original
        .first()
        .is_some_and(|&focused| matches_focus(&kept, focused, original, &kept.places()))
}

fn matches_focus(tree: &Tree, focused: PaneId, original: &[PaneId], remaining: &[PaneId]) -> bool {
    let standard = lead_others(focused, original);
    if original.len() == remaining.len() {
        return *tree == standard;
    }
    standard.keep(&|pane| remaining.contains(&pane)).as_ref() == Some(tree)
}
