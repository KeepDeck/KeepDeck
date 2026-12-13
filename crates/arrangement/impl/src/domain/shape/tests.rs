use keepdeck_lifecycle_api::PaneId;

use super::{Axis, Part, Side, Tree};

pub(crate) fn leaf(pane: u64) -> Tree {
    Tree::Leaf { pane: PaneId(pane) }
}

/// The split along `axis` of `parts`, each `(weight, tree)`.
pub(crate) fn split(axis: Axis, parts: Vec<(f64, Tree)>) -> Tree {
    Tree::Split {
        axis,
        parts: parts
            .into_iter()
            .map(|(weight, tree)| Part { weight, tree })
            .collect(),
    }
}

fn panes(ids: &[u64]) -> Vec<PaneId> {
    ids.iter().copied().map(PaneId).collect()
}

/// Lead on the left at 3, a column of two at 2 on the right.
fn lead_and_two() -> Tree {
    split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(3))])),
        ],
    )
}

#[test]
fn places_are_the_leaves_walked_depth_first_in_each_split_s_order() {
    let tree = split(
        Axis::Down,
        vec![
            (
                1.0,
                split(Axis::Across, vec![(1.0, leaf(7)), (1.0, leaf(2))]),
            ),
            (2.0, leaf(9)),
            (
                1.0,
                split(Axis::Across, vec![(1.0, leaf(4)), (1.0, leaf(1))]),
            ),
        ],
    );
    assert_eq!(tree.places(), panes(&[7, 2, 9, 4, 1]));
    assert_eq!(leaf(5).places(), panes(&[5]));
}

#[test]
fn a_tree_of_splits_of_two_parts_or_more_positive_weights_and_one_place_a_pane_is_valid() {
    assert!(lead_and_two().valid());
    assert!(leaf(1).valid());
    assert!(split(Axis::Across, vec![(0.001, leaf(1)), (1e9, leaf(2))]).valid());
}

#[test]
fn a_split_of_one_part_is_no_valid_tree() {
    assert!(!split(Axis::Across, vec![(1.0, leaf(1))]).valid());
    assert!(!split(Axis::Across, vec![]).valid());
    // Nested, too.
    let nested = split(
        Axis::Across,
        vec![
            (1.0, leaf(1)),
            (1.0, split(Axis::Down, vec![(1.0, leaf(2))])),
        ],
    );
    assert!(!nested.valid());
}

#[test]
fn a_weight_that_is_no_positive_finite_number_is_no_valid_tree() {
    for weight in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let tree = split(
            Axis::Across,
            vec![
                (1.0, leaf(1)),
                (
                    1.0,
                    split(Axis::Down, vec![(1.0, leaf(2)), (weight, leaf(3))]),
                ),
            ],
        );
        assert!(!tree.valid(), "weight {weight}");
    }
}

#[test]
fn a_pane_in_two_places_is_no_valid_tree() {
    let twice = split(
        Axis::Across,
        vec![
            (1.0, leaf(1)),
            (1.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(1))])),
        ],
    );
    assert!(!twice.valid());
}

#[test]
fn the_normal_form_drops_a_split_of_one_part_and_keeps_the_split_s_weight() {
    let tree = split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (2.0, split(Axis::Down, vec![(5.0, leaf(2))])),
        ],
    );
    assert_eq!(
        tree.normal(),
        Some(split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]))
    );
    // A split of one part at the root is that part.
    assert_eq!(
        split(Axis::Down, vec![(4.0, leaf(1))]).normal(),
        Some(leaf(1))
    );
    // A split of none is nothing.
    assert_eq!(split(Axis::Down, vec![]).normal(), None);
    // A tree already normal stays to the bit.
    assert_eq!(lead_and_two().normal(), Some(lead_and_two()));
}

#[test]
fn a_leaf_that_goes_closes_its_group_up_by_the_weights_that_stay() {
    let tree = split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (
                2.0,
                split(
                    Axis::Down,
                    vec![(1.0, leaf(2)), (4.0, leaf(3)), (2.0, leaf(4))],
                ),
            ),
        ],
    );
    assert_eq!(
        tree.keep(&|pane| pane != PaneId(3)),
        Some(split(
            Axis::Across,
            vec![
                (3.0, leaf(1)),
                (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (2.0, leaf(4))])),
            ],
        ))
    );
}

#[test]
fn a_group_left_with_one_part_is_that_part_at_the_group_s_weight() {
    assert_eq!(
        lead_and_two().keep(&|pane| pane != PaneId(3)),
        Some(split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]))
    );
}

#[test]
fn a_group_with_no_leaf_left_goes_whole() {
    let tree = split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(3))])),
            (1.0, leaf(4)),
        ],
    );
    assert_eq!(
        tree.keep(&|pane| ![PaneId(2), PaneId(3)].contains(&pane)),
        Some(split(Axis::Across, vec![(3.0, leaf(1)), (1.0, leaf(4))]))
    );
    assert_eq!(
        lead_and_two().keep(&|pane| pane == PaneId(1)),
        Some(leaf(1))
    );
    assert_eq!(lead_and_two().keep(&|_| false), None);
}

#[test]
fn a_pane_stood_beside_another_joins_its_group_weighing_as_it_does() {
    let mut after = lead_and_two();
    after.stand_beside(PaneId(2), PaneId(7), Side::After);
    let mut before = lead_and_two();
    before.stand_beside(PaneId(2), PaneId(7), Side::Before);
    let column = |ids: [u64; 3]| {
        split(
            Axis::Across,
            vec![
                (3.0, leaf(1)),
                (
                    2.0,
                    split(Axis::Down, ids.map(|id| (1.0, leaf(id))).to_vec()),
                ),
            ],
        )
    };
    assert_eq!(after, column([2, 7, 3]));
    assert_eq!(before, column([7, 2, 3]));
    // Beside the lead, at the lead's weight.
    let mut tree = lead_and_two();
    tree.stand_beside(PaneId(1), PaneId(7), Side::After);
    assert_eq!(tree.places(), panes(&[1, 7, 2, 3]));
    let Tree::Split { parts, .. } = &tree else {
        panic!("a split: {tree:?}");
    };
    assert_eq!(parts[1].weight, 3.0);
}

#[test]
fn a_pane_stood_beside_a_lone_leaf_stands_across_with_it() {
    let mut after = leaf(1);
    after.stand_beside(PaneId(1), PaneId(2), Side::After);
    assert_eq!(
        after,
        split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))])
    );
    let mut before = leaf(1);
    before.stand_beside(PaneId(1), PaneId(2), Side::Before);
    assert_eq!(
        before,
        split(Axis::Across, vec![(1.0, leaf(2)), (1.0, leaf(1))])
    );
}

#[test]
fn a_pane_stood_beside_no_place_leaves_the_tree_as_it_is() {
    let mut tree = lead_and_two();
    tree.stand_beside(PaneId(9), PaneId(7), Side::After);
    assert_eq!(tree, lead_and_two());
}
