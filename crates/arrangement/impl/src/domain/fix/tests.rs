use keepdeck_lifecycle_api::PaneId;
use keepdeck_terminal_api::Grid;

use super::fix;
use crate::domain::chrome::Reference;
use crate::domain::even::even_tree;
use crate::domain::shape::tests::{leaf, split};
use crate::domain::shape::{Axis, Shape, Tree};
use crate::domain::tile::tests::AT;
use crate::domain::tile::{grids_at_reference, Reference3};

fn panes(ids: &[u64]) -> Vec<PaneId> {
    ids.iter().copied().map(PaneId).collect()
}

/// A row across of `ids`, each weighing 1.
fn row(ids: &[u64]) -> Tree {
    split(
        Axis::Across,
        ids.iter().map(|&id| (1.0, leaf(id))).collect(),
    )
}

#[test]
fn every_member_shown_is_fixed_as_the_even_grid() {
    for n in 2..=9u64 {
        let members = panes(&(1..=n).rev().collect::<Vec<_>>());
        assert_eq!(fix(&members, &members), even_tree(&members), "n = {n}");
    }
}

#[test]
fn the_plan_s_five_with_the_analyst_hidden_stand_two_over_three() {
    // lead, impl-1, impl-2, reviewer, analyst; the analyst minimized: the
    // four shown stand two over two, the analyst back after the reviewer.
    let members = panes(&[1, 2, 3, 4, 5]);
    let tree = fix(&members, &panes(&[1, 2, 3, 4])).expect("five members");
    assert_eq!(
        tree,
        split(
            Axis::Down,
            vec![(1.0, row(&[1, 2])), (1.0, row(&[3, 4, 5]))]
        )
    );
    // In a window of 1440 × 900: lead and impl-1 85 × 24 over impl-2, the
    // reviewer and the analyst 56 × 24.
    let wide = Reference3 {
        reference: Reference {
            width: 1440.0,
            height: 900.0,
        },
        ..AT
    };
    let grids = grids_at_reference(&wide, &Shape::Custom(tree), &members);
    for (id, cols) in [(1, 85), (2, 85), (3, 56), (4, 56), (5, 56)] {
        assert_eq!(grids[&PaneId(id)], Grid { cols, rows: 24 }, "pane {id}");
    }
}

#[test]
fn a_member_hidden_stands_after_the_one_before_it_in_its_group() {
    // Three shown: a row of two over the third; the fourth, hidden, stands
    // after the third in its group — the column — not beside it in a row.
    let tree = fix(&panes(&[1, 2, 3, 4]), &panes(&[1, 2, 3])).expect("four members");
    assert_eq!(
        tree,
        split(
            Axis::Down,
            vec![(1.0, row(&[1, 2])), (1.0, leaf(3)), (1.0, leaf(4))]
        )
    );
}

#[test]
fn members_hidden_one_after_another_follow_each_other_in_the_deck_s_order() {
    let tree = fix(&panes(&[1, 2, 3, 4, 5]), &panes(&[1, 4])).expect("five members");
    assert_eq!(tree, row(&[1, 2, 3, 4, 5]));
}

#[test]
fn a_member_hidden_with_none_before_it_stands_before_the_first_place() {
    let tree = fix(&panes(&[1, 2, 3]), &panes(&[2, 3])).expect("three members");
    assert_eq!(tree, row(&[1, 2, 3]));
    let tree = fix(&panes(&[1, 2, 3, 4]), &panes(&[3, 2, 4])).expect("four members");
    assert_eq!(
        tree,
        split(Axis::Down, vec![(1.0, row(&[1, 2, 3])), (1.0, leaf(4))])
    );
}

#[test]
fn one_member_shown_or_none_still_fixes_every_member_s_place() {
    assert_eq!(fix(&panes(&[1, 2, 3]), &panes(&[2])), Some(row(&[1, 2, 3])));
    assert_eq!(fix(&panes(&[1, 2, 3]), &[]), Some(row(&[1, 2, 3])));
}

#[test]
fn fewer_than_two_members_fix_no_tree() {
    assert_eq!(fix(&[], &[]), None);
    assert_eq!(fix(&panes(&[1]), &panes(&[1])), None);
}
