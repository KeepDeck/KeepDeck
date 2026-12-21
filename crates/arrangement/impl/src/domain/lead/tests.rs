use std::collections::BTreeMap;

use keepdeck_lifecycle_api::{PaneId, TeamId};
use proptest::collection::vec;
use proptest::prelude::*;

use super::{lead_of, lead_others, LEAD_SHARE};
use crate::domain::chrome::Reference;
use crate::domain::frame::tests::{boxes, uncovered};
use crate::domain::frame::{frame, Frame, FrameAsk, StageView};
use crate::domain::reconcile::{reconcile, Member};
use crate::domain::shape::tests::{focused, leaf, split};
use crate::domain::shape::{Axis, Shape, Tree};
use crate::domain::tile::tests::{CELL, CHROME};
use crate::domain::tile::{grids_at_reference, Reference3};

/// Far below a pixel, far above f64's noise on a box of a few thousand.
const EPSILON: f64 = 1e-9;

/// The members `ids`, in this order; `lead` the one at the head, if any.
fn members(ids: &[u64], lead: Option<u64>) -> Vec<Member> {
    ids.iter()
        .map(|&id| Member {
            pane: PaneId(id),
            lead: Some(id) == lead,
        })
        .collect()
}

/// The stack of `ids` at the right, each as tall as the next.
fn stack(ids: &[u64]) -> Tree {
    split(Axis::Down, ids.iter().map(|&id| (1.0, leaf(id))).collect())
}

#[test]
fn the_lead_stands_at_the_left_at_three_fifths_and_the_others_stack_in_the_deck_s_order() {
    let tree = lead_others(PaneId(1), &members(&[1, 3, 2], Some(1)));
    assert_eq!(
        tree,
        split(Axis::Across, vec![(0.6, focused(1)), (0.4, stack(&[3, 2]))])
    );
}

#[test]
fn a_lead_anywhere_in_the_deck_stands_at_the_left() {
    let tree = lead_others(PaneId(5), &members(&[2, 3, 5, 4], Some(5)));
    assert_eq!(
        tree,
        split(
            Axis::Across,
            vec![(0.6, focused(5)), (0.4, stack(&[2, 3, 4]))]
        )
    );
}

#[test]
fn one_other_is_its_own_leaf() {
    let tree = lead_others(PaneId(2), &members(&[1, 2], Some(2)));
    assert_eq!(
        tree,
        split(Axis::Across, vec![(0.6, focused(2)), (0.4, leaf(1))])
    );
}

#[test]
fn seven_stand_as_the_lead_and_a_stack_of_six() {
    let tree = lead_others(PaneId(1), &members(&[1, 2, 3, 4, 5, 6, 7], Some(1)));
    assert_eq!(
        tree,
        split(
            Axis::Across,
            vec![(0.6, focused(1)), (0.4, stack(&[2, 3, 4, 5, 6, 7]))]
        )
    );
}

/// `left` and `right` side by side, as wide as each other.
fn pair(left: u64, right: u64) -> Tree {
    split(Axis::Across, vec![(1.0, leaf(left)), (1.0, leaf(right))])
}

#[test]
fn past_six_the_others_stand_in_two_columns_row_by_row_an_odd_last_one_across_both() {
    // The lead in the middle of the deck: the others keep the deck's order.
    let eight = lead_others(PaneId(4), &members(&[1, 2, 3, 4, 5, 6, 7, 8], Some(4)));
    let rows = vec![
        (1.0, pair(1, 2)),
        (1.0, pair(3, 5)),
        (1.0, pair(6, 7)),
        (1.0, leaf(8)),
    ];
    assert_eq!(
        eight,
        split(
            Axis::Across,
            vec![(0.6, focused(4)), (0.4, split(Axis::Down, rows))]
        )
    );
    let nine = lead_others(PaneId(1), &members(&[1, 2, 3, 4, 5, 6, 7, 8, 9], Some(1)));
    let rows = [(2, 3), (4, 5), (6, 7), (8, 9)].map(|(left, right)| (1.0, pair(left, right)));
    assert_eq!(
        nine,
        split(
            Axis::Across,
            vec![(0.6, focused(1)), (0.4, split(Axis::Down, rows.into()))]
        )
    );
}

/// In the least window every other keeps two rows up to a team of thirteen:
/// six of them in a column, twelve in two.
#[test]
fn the_others_keep_two_rows_in_the_least_window_up_to_thirteen_members() {
    let least = Reference3 {
        reference: Reference {
            width: 800.0,
            height: 500.0,
        },
        chrome: CHROME,
        cell: CELL,
    };
    for n in 2..=13 {
        let ids: Vec<u64> = (1..=n).collect();
        let shape = Shape::Custom(lead_others(PaneId(1), &members(&ids, Some(1))));
        let panes: Vec<PaneId> = ids.iter().copied().map(PaneId).collect();
        let grids = grids_at_reference(&least, &shape, &panes);
        assert_eq!(grids.len(), panes.len(), "{n}");
        assert!(grids.values().all(|grid| grid.rows >= 2), "{n}: {grids:?}");
    }
}

#[test]
fn a_lead_alone_stands_alone() {
    assert_eq!(lead_others(PaneId(1), &members(&[1], Some(1))), focused(1));
}

#[test]
fn the_lead_is_the_first_the_roles_put_at_the_head_in_the_deck_s_order() {
    let mut two = members(&[4, 2, 3], Some(2));
    two[2].lead = true;
    assert_eq!(lead_of(&two), Some(PaneId(2)));
    assert_eq!(lead_of(&members(&[4, 2, 3], Some(3))), Some(PaneId(3)));
    assert_eq!(lead_of(&members(&[4, 2, 3], None)), None);
    assert_eq!(lead_of(&[]), None);
}

/// The frame of the team `ids` in lead + others around `lead`, the members
/// `hidden` off the tiles.
fn laid(ids: &[u64], lead: u64, hidden: &[u64]) -> Frame {
    let ask = FrameAsk {
        team: TeamId("team-1".into()),
        members: ids.iter().copied().map(PaneId).collect(),
        view: StageView {
            hidden: hidden.iter().copied().map(PaneId).collect(),
            maximized: None,
        },
    };
    let tree = lead_others(PaneId(lead), &members(ids, Some(lead)));
    frame(&CHROME, &ask, &Shape::Custom(tree))
}

#[test]
fn the_lead_s_right_edge_is_the_line_at_three_fifths_and_the_stack_shares_the_height() {
    let frame = laid(&[2, 1, 3, 4], 1, &[]);
    let tiles = boxes(&frame, 1000.0, 600.0);
    let (lead, stack): (Vec<_>, Vec<_>) = frame
        .tiles
        .iter()
        .zip(&tiles)
        .partition(|(tile, _)| tile.pane == PaneId(1));
    let [(lead, lead_box)] = lead.as_slice() else {
        panic!("the lead has one tile: {frame:?}");
    };
    let line = frame.across[lead.right.line as usize];
    assert!(
        (line.of - LEAD_SHARE).abs() <= EPSILON,
        "the lead's right edge stands on {line:?}"
    );
    assert_eq!(lead.right.px, 0.0, "on the line itself");
    // 1000 less 6 and 6 of padding, less one gap: 982 px, 3 to 2.
    assert!((lead_box[2] - 0.6 * 982.0).abs() <= EPSILON, "{lead_box:?}");
    assert_eq!(stack.len(), 3, "{frame:?}");
    for (tile, others) in &stack {
        assert_eq!(
            tile.left.line, lead.right.line,
            "{:?} starts at the line",
            tile.pane
        );
        assert_eq!(tile.left.px, CHROME.gap, "{:?} a gap past it", tile.pane);
        assert!(
            (others[3] - stack[0].1[3]).abs() <= EPSILON,
            "{:?} as tall as the next: {tiles:?}",
            tile.pane
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever the team's size, up to the deck's sixteen, wherever its lead is in
    /// the deck, whoever is hidden and whatever the box at least the
    /// reference stage: the tiles shown cover the box but for the padding
    /// and the gaps, and the shape is no even grid — reconciled with its
    /// members, it stays as it is.
    #[test]
    fn lead_others_covers_the_stage_and_is_no_even_grid(
        n in 2u64..=16,
        at in 0usize..16,
        hidden in vec(any::<bool>(), 16),
        width in 742.0f64..4000.0,
        height in 470.0f64..3000.0,
    ) {
        let ids: Vec<u64> = (1..=n).collect();
        let lead = ids[at % ids.len()];
        let team = members(&ids, Some(lead));
        let tree = lead_others(PaneId(lead), &team);
        let shape = Shape::Custom(tree);
        prop_assert_eq!(reconcile(&shape, &team, &BTreeMap::new(), None), shape.clone());

        let hiding: Vec<u64> = ids.iter().zip(&hidden).filter(|(_, hide)| **hide).map(|(id, _)| *id).collect();
        let frame = laid(&ids, lead, &hiding);
        let shown: Vec<PaneId> = ids.iter().filter(|id| !hiding.contains(id)).copied().map(PaneId).collect();
        prop_assert_eq!(frame.tiles.iter().map(|tile| tile.pane).collect::<Vec<_>>(), shown);
        let tiles = boxes(&frame, width, height);
        let wrong = uncovered(&tiles, width, height, &CHROME);
        prop_assert!(wrong.is_none(), "{}", wrong.unwrap_or_default());
    }
}
