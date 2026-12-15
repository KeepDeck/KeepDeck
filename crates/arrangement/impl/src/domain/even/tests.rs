use keepdeck_lifecycle_api::PaneId;

use super::{even_tree, is_even, rows};
use crate::domain::shape::tests::{leaf, split};
use crate::domain::shape::{Axis, Tree};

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

/// A split down of `rows`, each weighing 1.
fn column(rows: Vec<Tree>) -> Tree {
    split(
        Axis::Down,
        rows.into_iter().map(|tree| (1.0, tree)).collect(),
    )
}

#[test]
fn no_tiles_stand_in_no_rows() {
    assert_eq!(rows(0), Vec::<usize>::new());
}

#[test]
fn rows_hold_the_square_s_side_and_the_last_holds_what_is_left() {
    // (n, tiles in a full row, rows, tiles in the last row): the columns and
    // rows of the grid the stage laid out before, and its last row's length.
    let table: [(usize, usize, usize, usize); 16] = [
        (1, 1, 1, 1),
        (2, 2, 1, 2),
        (3, 2, 2, 1),
        (4, 2, 2, 2),
        (5, 3, 2, 2),
        (6, 3, 2, 3),
        (7, 3, 3, 1),
        (8, 3, 3, 2),
        (9, 3, 3, 3),
        (10, 4, 3, 2),
        (11, 4, 3, 3),
        (12, 4, 3, 4),
        (13, 4, 4, 1),
        (14, 4, 4, 2),
        (15, 4, 4, 3),
        (16, 4, 4, 4),
    ];
    for (n, across, down, last) in table {
        let mut expected = vec![across; down - 1];
        expected.push(last);
        assert_eq!(rows(n), expected, "n = {n}");
    }
}

#[test]
fn every_tile_stands_in_one_row() {
    for n in 0..=64 {
        assert_eq!(rows(n).iter().sum::<usize>(), n, "n = {n}");
    }
}

#[test]
fn the_even_tree_is_its_rows_down_each_row_across_in_the_deck_s_order() {
    assert_eq!(even_tree(&panes(&[1, 2])), Some(row(&[1, 2])));
    assert_eq!(
        even_tree(&panes(&[1, 2, 3])),
        Some(column(vec![row(&[1, 2]), leaf(3)]))
    );
    assert_eq!(
        even_tree(&panes(&[1, 2, 3, 4])),
        Some(column(vec![row(&[1, 2]), row(&[3, 4])]))
    );
    assert_eq!(
        even_tree(&panes(&[1, 2, 3, 4, 5])),
        Some(column(vec![row(&[1, 2, 3]), row(&[4, 5])]))
    );
    assert_eq!(
        even_tree(&panes(&[1, 2, 3, 4, 5, 6])),
        Some(column(vec![row(&[1, 2, 3]), row(&[4, 5, 6])]))
    );
    assert_eq!(
        even_tree(&panes(&[1, 2, 3, 4, 5, 6, 7])),
        Some(column(vec![row(&[1, 2, 3]), row(&[4, 5, 6]), leaf(7)]))
    );
    // The deck's order, not the panes' numbers.
    assert_eq!(
        even_tree(&panes(&[9, 4, 7])),
        Some(column(vec![row(&[9, 4]), leaf(7)]))
    );
}

#[test]
fn the_even_tree_holds_every_member_once_in_the_rows_of_the_even_grid() {
    for n in 2..=16u64 {
        let members: Vec<u64> = (1..=n).rev().collect();
        let tree = even_tree(&panes(&members)).expect("two members or more");
        assert_eq!(tree.places(), panes(&members), "n = {n}");
        assert!(tree.valid(), "n = {n}");
        let counts: Vec<usize> = match &tree {
            Tree::Split {
                axis: Axis::Down,
                parts,
            } => parts.iter().map(|part| part.tree.places().len()).collect(),
            _ => vec![n as usize],
        };
        assert_eq!(counts, rows(n as usize), "n = {n}");
    }
}

#[test]
fn fewer_than_two_members_have_no_even_tree_and_no_tree_is_even_for_them() {
    assert_eq!(even_tree(&[]), None);
    assert_eq!(even_tree(&panes(&[1])), None);
    assert!(!is_even(&leaf(1), &panes(&[1])));
}

#[test]
fn the_even_tree_is_even_and_so_is_one_weighing_the_same_otherwise() {
    for n in 2..=16u64 {
        let members = panes(&(1..=n).collect::<Vec<_>>());
        let tree = even_tree(&members).expect("two members or more");
        assert!(is_even(&tree, &members), "n = {n}");
    }
    // Equal weights, not ones.
    let heavy = split(
        Axis::Down,
        vec![
            (
                2.5,
                split(Axis::Across, vec![(7.0, leaf(1)), (7.0, leaf(2))]),
            ),
            (2.5, leaf(3)),
        ],
    );
    assert!(is_even(&heavy, &panes(&[1, 2, 3])));
}

#[test]
fn a_tree_is_judged_in_its_normal_form() {
    let wrapped = split(Axis::Across, vec![(4.0, row(&[1, 2]))]);
    assert!(is_even(&wrapped, &panes(&[1, 2])));
}

#[test]
fn a_split_whose_parts_weigh_differently_is_not_even() {
    let tree = split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]);
    assert!(!is_even(&tree, &panes(&[1, 2])));
    let inner = column(vec![
        split(Axis::Across, vec![(1.0, leaf(1)), (1.5, leaf(2))]),
        leaf(3),
    ]);
    assert!(!is_even(&inner, &panes(&[1, 2, 3])));
}

#[test]
fn leaves_out_of_the_deck_s_order_are_not_even() {
    let tree = even_tree(&panes(&[1, 2, 3, 4])).expect("four members");
    assert!(!is_even(&tree, &panes(&[2, 1, 3, 4])));
}

#[test]
fn a_member_back_from_hiding_in_another_slot_keeps_the_shape_a_shape() {
    // Four hidden while the shape was made: it came back under 3, not
    // beside it. The members it shows alone are the even grid of three; the
    // shape, judged by every member, is not the even grid of four.
    let tree = column(vec![row(&[1, 2]), leaf(3), leaf(4)]);
    let shown = tree.keep(&|pane| pane != PaneId(4)).expect("three stay");
    assert!(is_even(&shown, &panes(&[1, 2, 3])));
    assert!(!is_even(&tree, &panes(&[1, 2, 3, 4])));
    // Judged against fewer members than it holds places for, it is not
    // even either.
    assert!(!is_even(&tree, &panes(&[1, 2, 3])));
}

#[test]
fn a_split_along_the_other_axis_is_not_even() {
    // Two stand side by side in the even grid, not one over the other.
    let stacked = split(Axis::Down, vec![(1.0, leaf(1)), (1.0, leaf(2))]);
    assert!(!is_even(&stacked, &panes(&[1, 2])));
}

#[test]
fn two_columns_of_two_are_not_the_even_grid_of_four() {
    let columns = split(
        Axis::Across,
        vec![
            (1.0, split(Axis::Down, vec![(1.0, leaf(1)), (1.0, leaf(3))])),
            (1.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(4))])),
        ],
    );
    assert!(!is_even(&columns, &panes(&[1, 2, 3, 4])));
}
