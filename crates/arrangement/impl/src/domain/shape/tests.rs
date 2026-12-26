use keepdeck_lifecycle_api::PaneId;

use super::{Axis, Part, Side, Tree};

pub(crate) fn leaf(pane: u64) -> Tree {
    Tree::leaf(PaneId(pane))
}

/// The tile of `pane`, Focus's place.
pub(crate) fn focused(pane: u64) -> Tree {
    Tree::Leaf {
        pane: PaneId(pane),
        focused: true,
    }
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

/// Numbers drawn from a seed (splitmix64): the trees and orders a
/// property is checked over, the same for the same seed.
pub(crate) struct Seeded(pub(crate) u64);

impl Seeded {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..n`; `n` is not 0.
    pub(crate) fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).expect("below n, which is a usize")
    }

    /// `items` in an order drawn.
    pub(crate) fn shuffled<T: Copy>(&mut self, items: &[T]) -> Vec<T> {
        let mut items = items.to_vec();
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
        items
    }
}

/// A valid tree over `panes`, in their order: each split of two to four
/// runs of them along an axis drawn, each part weighing 0.5 to 4.
pub(crate) fn tree_of(panes: &[PaneId], seeded: &mut Seeded) -> Tree {
    if let [pane] = panes {
        return Tree::leaf(*pane);
    }
    let k = 2 + seeded.below((panes.len() - 1).min(3));
    let mut cuts = seeded.shuffled(&(1..panes.len()).collect::<Vec<_>>());
    cuts.truncate(k - 1);
    cuts.sort_unstable();
    let axis = if seeded.below(2) == 0 {
        Axis::Across
    } else {
        Axis::Down
    };
    let mut parts = Vec::with_capacity(k);
    let mut from = 0;
    for to in cuts.into_iter().chain([panes.len()]) {
        let weight = 0.5 * (1 + seeded.below(8)) as f64;
        parts.push(Part {
            weight,
            tree: tree_of(&panes[from..to], seeded),
        });
        from = to;
    }
    Tree::Split { axis, parts }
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

#[test]
fn a_tree_drawn_is_valid_and_holds_every_pane_in_order() {
    for seed in 0..64 {
        let ids: Vec<u64> = (1..=8).collect();
        for n in 1..=8 {
            let tree = tree_of(&panes(&ids[..n]), &mut Seeded(seed));
            assert!(tree.valid(), "seed {seed}, n {n}: {tree:?}");
            assert_eq!(tree.places(), panes(&ids[..n]), "seed {seed}");
        }
    }
}

#[test]
fn a_halved_tile_splits_the_other_way_from_its_group_at_its_weight() {
    let mut tree = lead_and_two();
    tree.halve(PaneId(3), PaneId(7));
    assert_eq!(
        tree,
        split(
            Axis::Across,
            vec![
                (3.0, leaf(1)),
                (
                    2.0,
                    split(
                        Axis::Down,
                        vec![
                            (1.0, leaf(2)),
                            (
                                1.0,
                                split(Axis::Across, vec![(1.0, leaf(3)), (1.0, leaf(7))])
                            ),
                        ],
                    ),
                ),
            ],
        )
    );
    let mut lead = lead_and_two();
    lead.halve(PaneId(1), PaneId(7));
    let Tree::Split { parts, .. } = &lead else {
        panic!("a split: {lead:?}");
    };
    assert_eq!(parts[0].weight, 3.0);
    assert_eq!(
        parts[0].tree,
        split(Axis::Down, vec![(1.0, leaf(1)), (1.0, leaf(7))])
    );
}

#[test]
fn a_lone_leaf_halved_stands_across_and_no_place_halved_leaves_the_tree() {
    let mut lone = leaf(1);
    lone.halve(PaneId(1), PaneId(2));
    assert_eq!(
        lone,
        split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))])
    );
    let mut tree = lead_and_two();
    tree.halve(PaneId(9), PaneId(7));
    assert_eq!(tree, lead_and_two());
}

#[test]
fn a_pane_s_group_is_the_split_its_leaf_is_a_part_of() {
    let tree = lead_and_two();
    assert_eq!(tree.group_of(PaneId(1)), Some(&tree));
    let Tree::Split { parts, .. } = &tree else {
        panic!("a split");
    };
    assert_eq!(tree.group_of(PaneId(3)), Some(&parts[1].tree));
    assert_eq!(tree.group_of(PaneId(9)), None);
    assert_eq!(leaf(1).group_of(PaneId(1)), None);
}

#[test]
fn two_swapped_trade_their_leaves_and_every_weight_stays_where_it_was() {
    let mut tree = lead_and_two();
    tree.swap(PaneId(1), PaneId(3));
    assert_eq!(
        tree,
        split(
            Axis::Across,
            vec![
                (3.0, leaf(3)),
                (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(1))])),
            ],
        )
    );
    // Both ways round, the same.
    let mut back = lead_and_two();
    back.swap(PaneId(3), PaneId(1));
    assert_eq!(back, tree);
}

#[test]
fn a_tile_split_along_its_group_shares_its_weight_half_each_on_the_side_asked() {
    let column = |parts: Vec<(f64, u64)>| {
        split(
            Axis::Across,
            vec![
                (3.0, leaf(1)),
                (
                    2.0,
                    split(
                        Axis::Down,
                        parts.into_iter().map(|(w, id)| (w, leaf(id))).collect(),
                    ),
                ),
            ],
        )
    };
    let mut after = lead_and_two();
    after.split_with(PaneId(2), PaneId(7), Axis::Down, Side::After);
    assert_eq!(after, column(vec![(0.5, 2), (0.5, 7), (1.0, 3)]));
    let mut before = lead_and_two();
    before.split_with(PaneId(3), PaneId(7), Axis::Down, Side::Before);
    assert_eq!(before, column(vec![(1.0, 2), (0.5, 7), (0.5, 3)]));
    // The lead's group goes across: its weight shared, the two halves of 3.
    let mut lead = lead_and_two();
    lead.split_with(PaneId(1), PaneId(7), Axis::Across, Side::After);
    let Tree::Split { parts, .. } = &lead else {
        panic!("a split: {lead:?}");
    };
    let weighed: Vec<(f64, Vec<PaneId>)> = parts
        .iter()
        .map(|part| (part.weight, part.tree.places()))
        .collect();
    assert_eq!(
        weighed,
        [
            (1.5, panes(&[1])),
            (1.5, panes(&[7])),
            (2.0, panes(&[2, 3]))
        ]
    );
}

#[test]
fn a_tile_split_the_other_way_from_its_group_becomes_the_two_equal_at_its_weight() {
    let mut right = lead_and_two();
    right.split_with(PaneId(3), PaneId(7), Axis::Across, Side::After);
    let mut left = lead_and_two();
    left.split_with(PaneId(3), PaneId(7), Axis::Across, Side::Before);
    let column = |pair: Tree| {
        split(
            Axis::Across,
            vec![
                (3.0, leaf(1)),
                (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, pair)])),
            ],
        )
    };
    assert_eq!(
        right,
        column(split(Axis::Across, vec![(1.0, leaf(3)), (1.0, leaf(7))]))
    );
    assert_eq!(
        left,
        column(split(Axis::Across, vec![(1.0, leaf(7)), (1.0, leaf(3))]))
    );
    let mut above = lead_and_two();
    above.split_with(PaneId(1), PaneId(7), Axis::Down, Side::Before);
    let Tree::Split { parts, .. } = &above else {
        panic!("a split: {above:?}");
    };
    assert_eq!(parts[0].weight, 3.0);
    assert_eq!(
        parts[0].tree,
        split(Axis::Down, vec![(1.0, leaf(7)), (1.0, leaf(1))])
    );
}

#[test]
fn a_lone_leaf_split_becomes_the_two_along_the_axis_and_no_place_split_leaves_the_tree() {
    let mut below = leaf(1);
    below.split_with(PaneId(1), PaneId(2), Axis::Down, Side::After);
    assert_eq!(
        below,
        split(Axis::Down, vec![(1.0, leaf(1)), (1.0, leaf(2))])
    );
    let mut left = leaf(1);
    left.split_with(PaneId(1), PaneId(2), Axis::Across, Side::Before);
    assert_eq!(
        left,
        split(Axis::Across, vec![(1.0, leaf(2)), (1.0, leaf(1))])
    );
    let mut tree = lead_and_two();
    tree.split_with(PaneId(9), PaneId(7), Axis::Down, Side::After);
    assert_eq!(tree, lead_and_two());
}

#[test]
fn a_pane_stands_on_a_line_of_its_own_after_the_anchor_s_group_weighing_as_it_does() {
    let pair = split(Axis::Across, vec![(1.0, leaf(2)), (4.0, leaf(3))]);
    let lines = |lines: Vec<(f64, Tree)>| {
        split(
            Axis::Across,
            vec![(3.0, leaf(1)), (2.0, split(Axis::Down, lines))],
        )
    };
    let mut tree = lines(vec![(2.0, pair.clone()), (1.0, leaf(4))]);
    assert_eq!(
        tree.group_around(PaneId(3)).map(Tree::places),
        Some([2, 3, 4].map(PaneId).to_vec())
    );
    tree.stand_after_group(PaneId(3), PaneId(5));
    assert_eq!(
        tree,
        lines(vec![(2.0, pair.clone()), (2.0, leaf(5)), (1.0, leaf(4))])
    );

    // Its group is the whole tree, or it has no leaf: nowhere to stand.
    for anchor in [3, 9] {
        let mut alone = pair.clone();
        assert_eq!(alone.group_around(PaneId(anchor)), None, "{anchor}");
        alone.stand_after_group(PaneId(anchor), PaneId(5));
        assert_eq!(alone, pair, "{anchor}");
    }
}

#[test]
fn focus_s_mark_stays_on_its_place_when_panes_trade_and_goes_with_its_leaf_or_its_whole_tile() {
    let column = split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(3))]);
    let tree = split(Axis::Across, vec![(0.6, focused(1)), (0.4, column)]);
    assert_eq!(tree.focus(), Some(PaneId(1)));
    assert_eq!(lead_and_two().focus(), None);

    let mut traded = tree.clone();
    traded.swap(PaneId(1), PaneId(3));
    assert_eq!(traded.focus(), Some(PaneId(3)), "whoever stands there");

    let left = tree.keep(&|pane| pane != PaneId(1)).expect("two stay");
    assert_eq!(left.focus(), None, "its pane gone");

    for axis in [Axis::Across, Axis::Down] {
        let mut shared = tree.clone();
        shared.split_with(PaneId(1), PaneId(4), axis, Side::After);
        assert_eq!(shared.focus(), None, "{axis:?}");
        let mut other = tree.clone();
        other.split_with(PaneId(2), PaneId(4), axis, Side::After);
        assert_eq!(other.focus(), Some(PaneId(1)), "{axis:?}");
    }
}
