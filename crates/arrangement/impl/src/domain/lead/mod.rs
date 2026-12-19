//! Focus puts one pane on the left and stacks the others on the right.
//! The selected member leads this layout. The team lead is the default.
//!
//! The rules it holds:
//!
//! - THE TEAM LEAD IS THE FIRST MEMBER THE ROLES PUT AT THE HEAD, in the deck's
//!   order. A team with none has no lead.
//! - THE CHOSEN PANE STANDS AT THE LEFT, `LEAD_SHARE` OF THE WIDTH, wherever it is
//!   in the deck. The others take the rest, stacked in the deck's order,
//!   each as tall as the next — the hidden ones too: the shape holds their
//!   places. One other is its own leaf.

#[cfg(test)]
mod tests;

use keepdeck_lifecycle_api::PaneId;

use super::reconcile::Member;
use super::shape::{Axis, Part, Tree};

/// The share of the width the lead stands in; the stack of the others takes
/// the rest.
pub const LEAD_SHARE: f64 = 0.6;

/// The team's lead: its first member the roles put at the head, in the
/// deck's order — none, when the roles put none there.
pub fn lead_of(members: &[Member]) -> Option<PaneId> {
    members
        .iter()
        .find(|member| member.lead)
        .map(|member| member.pane)
}

/// `lead` at the left, [`LEAD_SHARE`] of the width; the others of
/// `members`, in the deck's order, stacked at the right, each as tall as the
/// next. One other is its leaf; with none, the lead stands alone.
pub fn lead_others(lead: PaneId, members: &[Member]) -> Tree {
    let part = |weight, tree| Part { weight, tree };
    let others: Vec<PaneId> = members
        .iter()
        .map(|member| member.pane)
        .filter(|&pane| pane != lead)
        .collect();
    let stack = match others.as_slice() {
        [] => return Tree::Leaf { pane: lead },
        [one] => Tree::Leaf { pane: *one },
        _ => Tree::Split {
            axis: Axis::Down,
            parts: others
                .iter()
                .map(|&pane| part(1.0, Tree::Leaf { pane }))
                .collect(),
        },
    };
    Tree::Split {
        axis: Axis::Across,
        parts: vec![
            part(LEAD_SHARE, Tree::Leaf { pane: lead }),
            part(1.0 - LEAD_SHARE, stack),
        ],
    }
}
