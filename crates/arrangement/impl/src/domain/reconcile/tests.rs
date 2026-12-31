use std::collections::BTreeMap;

use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal_api::Grid;
use proptest::collection::vec;
use proptest::prelude::*;

use super::{is_small, reconcile, Member};
use crate::domain::chrome::Reference;
use crate::domain::frame::tests::boxes;
use crate::domain::frame::{frame, FrameAsk, StageView};
use crate::domain::lead::lead_others;
use crate::domain::shape::tests::{focused, leaf, split, tree_of, Seeded};
use crate::domain::shape::{Axis, Kept, Shape, Side, Tree};
use crate::domain::tile::tests::AT;
use crate::domain::tile::{grids_at_reference, Reference3};

/// Far below a pixel, far above f64's noise on a stage of a few hundred.
const EPSILON: f64 = 1e-9;

/// The members `ids`, in this order, `lead` at the head.
fn members(ids: &[u64], lead: Option<u64>) -> Vec<Member> {
    ids.iter()
        .map(|&id| Member {
            pane: PaneId(id),
            lead: Some(id) == lead,
        })
        .collect()
}

fn no_arrivals() -> BTreeMap<PaneId, PaneId> {
    BTreeMap::new()
}

/// The fork `pane` arrived after `source`.
fn arrived(pane: u64, source: u64) -> BTreeMap<PaneId, PaneId> {
    BTreeMap::from([(PaneId(pane), PaneId(source))])
}

/// A column down of `parts`, each `(weight, id)`.
fn column(parts: &[(f64, u64)]) -> Tree {
    split(
        Axis::Down,
        parts
            .iter()
            .map(|&(weight, id)| (weight, leaf(id)))
            .collect(),
    )
}

/// The lead on the left at 3 to 2, the `others` in a column on the right,
/// each weighing 1.
fn lead_and(others: &[u64]) -> Tree {
    let others: Vec<(f64, u64)> = others.iter().map(|&id| (1.0, id)).collect();
    split(Axis::Across, vec![(3.0, leaf(1)), (2.0, column(&others))])
}

/// `shape` reconciled with the team `ids`, the lead first, at the
/// reference [`AT`].
fn with(shape: Tree, ids: &[u64], arrivals: &BTreeMap<PaneId, PaneId>) -> Shape {
    reconcile(
        &Shape::Custom(shape),
        &members(ids, Some(1)),
        arrivals,
        Some(&AT),
    )
}

#[test]
fn the_even_grid_and_a_row_this_build_cannot_read_stay_as_they_are() {
    let kept = Shape::Unreadable(Kept("{\"v\":9}".into()));
    for shape in [Shape::Even, kept] {
        for ids in [&[1, 2, 3][..], &[1], &[], &[4, 5, 6, 7]] {
            let got = reconcile(&shape, &members(ids, Some(1)), &arrived(7, 4), Some(&AT));
            assert_eq!(got, shape, "{ids:?}");
        }
    }
}

#[test]
fn who_left_goes_and_its_group_closes_up_by_the_weights_that_stay() {
    let tree = split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (2.0, column(&[(1.0, 2), (2.0, 3), (1.0, 4)])),
        ],
    );
    assert_eq!(
        with(tree, &[1, 2, 4], &no_arrivals()),
        Shape::Custom(split(
            Axis::Across,
            vec![(3.0, leaf(1)), (2.0, column(&[(1.0, 2), (1.0, 4)]))],
        ))
    );
}

#[test]
fn fewer_than_two_places_left_is_the_even_grid() {
    let tree = split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]);
    for ids in [&[1][..], &[2], &[], &[1, 5], &[5, 6]] {
        assert_eq!(
            with(tree.clone(), ids, &no_arrivals()),
            Shape::Even,
            "{ids:?}"
        );
    }
}

#[test]
fn focus_survives_when_its_pane_is_alone_and_returns_to_sixty_forty() {
    let before = lead_others(PaneId(2), &[1, 2].map(PaneId));
    let alone = with(before.clone(), &[2], &no_arrivals());
    assert_eq!(alone, Shape::Custom(focused(2)));
    assert_eq!(
        reconcile(&alone, &members(&[2], None), &no_arrivals(), Some(&AT)),
        alone
    );

    let team = members(&[3, 2], Some(3));
    let restored = Shape::Custom(lead_others(PaneId(2), &[3, 2].map(PaneId)));
    assert_eq!(
        reconcile(&alone, &team, &no_arrivals(), Some(&AT)),
        restored
    );
    assert_eq!(
        reconcile(
            &Shape::Custom(before.clone()),
            &team,
            &no_arrivals(),
            Some(&AT)
        ),
        restored
    );
    assert_eq!(with(before, &[1, 3], &no_arrivals()), Shape::Even);
}

#[test]
fn a_shape_that_is_the_even_grid_again_is_the_even_grid() {
    // Four leaves the second row: a row of two over the third, the even
    // grid of three.
    let tree = split(
        Axis::Down,
        vec![
            (
                1.0,
                split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))]),
            ),
            (
                1.0,
                split(Axis::Across, vec![(2.0, leaf(3)), (1.0, leaf(4))]),
            ),
        ],
    );
    assert_eq!(with(tree, &[1, 2, 3], &no_arrivals()), Shape::Even);
    // A newcomer halving the fourth makes the even grid of five.
    let tree = split(
        Axis::Down,
        vec![
            (
                1.0,
                split(
                    Axis::Across,
                    vec![(1.0, leaf(1)), (1.0, leaf(2)), (1.0, leaf(3))],
                ),
            ),
            (1.0, leaf(4)),
        ],
    );
    assert_eq!(with(tree, &[1, 2, 3, 4, 5], &no_arrivals()), Shape::Even);
}

#[test]
fn a_shape_of_the_even_grid_s_lines_out_of_the_deck_s_order_is_the_person_s() {
    // The even grid of four, 3 and 4 swapped in its second row: no one
    // left, no one came, and it stays the person's as it is.
    let tree = split(
        Axis::Down,
        vec![
            (
                1.0,
                split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))]),
            ),
            (
                1.0,
                split(Axis::Across, vec![(1.0, leaf(4)), (1.0, leaf(3))]),
            ),
        ],
    );
    assert_eq!(
        with(tree.clone(), &[1, 2, 3, 4], &no_arrivals()),
        Shape::Custom(tree)
    );
}

#[test]
fn the_even_grid_once_left_holds_whoever_comes_next() {
    // Four leaves: the even grid of three, which the newcomer joins — not a
    // column under the third, as it would stand in an arrangement.
    let tree = split(
        Axis::Down,
        vec![
            (
                1.0,
                split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))]),
            ),
            (
                1.0,
                split(Axis::Across, vec![(2.0, leaf(3)), (1.0, leaf(4))]),
            ),
        ],
    );
    let got = reconcile(
        &Shape::Custom(tree),
        &members(&[1, 2, 3, 5], None),
        &no_arrivals(),
        Some(&AT),
    );
    assert_eq!(got, Shape::Even);
}

#[test]
fn a_newcomer_halves_the_newest_s_tile_when_the_lead_is_in_its_group() {
    let tree = split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]);
    assert_eq!(
        with(tree, &[1, 2, 3], &no_arrivals()),
        Shape::Custom(split(
            Axis::Across,
            vec![(3.0, leaf(1)), (2.0, column(&[(1.0, 2), (1.0, 3)]))],
        ))
    );
}

#[test]
fn a_newcomer_halves_the_newest_s_tile_when_the_lead_is_deeper_in_its_group() {
    // The newest, 3, is a part of the split down; the lead stands in that
    // split's row above it.
    let tree = split(
        Axis::Down,
        vec![
            (
                2.0,
                split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))]),
            ),
            (1.0, leaf(3)),
        ],
    );
    assert_eq!(
        with(tree, &[1, 2, 3, 4], &no_arrivals()),
        Shape::Custom(split(
            Axis::Down,
            vec![
                (
                    2.0,
                    split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))])
                ),
                (
                    1.0,
                    split(Axis::Across, vec![(1.0, leaf(3)), (1.0, leaf(4))])
                ),
            ],
        ))
    );
}

#[test]
fn a_newcomer_stands_after_the_newest_in_its_group_when_the_lead_is_not_in_it() {
    // Lead and others: the fifth observer joins the column — five of
    // 67 × 8 in a window of 1440 × 900, the lead as it was.
    let got = with(lead_and(&[2, 3, 4, 5]), &[1, 2, 3, 4, 5, 6], &no_arrivals());
    assert_eq!(got, Shape::Custom(lead_and(&[2, 3, 4, 5, 6])));
    let wide = Reference3 {
        reference: Reference {
            width: 1440.0,
            height: 900.0,
        },
        ..AT
    };
    let grids = grids_at_reference(&wide, &got, &[1, 2, 3, 4, 5, 6].map(PaneId));
    assert_eq!(
        grids[&PaneId(1)],
        Grid {
            cols: 102,
            rows: 52
        }
    );
    for id in 2..=6 {
        assert_eq!(grids[&PaneId(id)], Grid { cols: 67, rows: 8 }, "pane {id}");
    }
}

#[test]
fn a_newcomer_weighs_as_the_newest_it_stands_after() {
    let tree = split(
        Axis::Across,
        vec![(3.0, leaf(1)), (2.0, column(&[(1.0, 2), (2.5, 3)]))],
    );
    assert_eq!(
        with(tree, &[1, 2, 3, 4], &no_arrivals()),
        Shape::Custom(split(
            Axis::Across,
            vec![
                (3.0, leaf(1)),
                (2.0, column(&[(1.0, 2), (2.5, 3), (2.5, 4)])),
            ],
        ))
    );
}

#[test]
fn the_newest_is_the_greatest_pane_not_the_last_place() {
    let got = with(lead_and(&[5, 2]), &[1, 5, 2, 6], &no_arrivals());
    assert_eq!(got, Shape::Custom(lead_and(&[5, 6, 2])));
}

#[test]
fn newcomers_stand_one_at_a_time_in_the_deck_s_order() {
    // 7 comes before 6 in the deck: it stands first, after 4, and 6 then
    // stands after the newest, 7.
    let got = with(lead_and(&[2, 3, 4]), &[1, 2, 3, 4, 7, 6], &no_arrivals());
    assert_eq!(got, Shape::Custom(lead_and(&[2, 3, 4, 7, 6])));
    let first = with(lead_and(&[2, 3, 4]), &[1, 2, 3, 4, 7], &no_arrivals());
    let Shape::Custom(first) = first else {
        panic!("still the person's: {first:?}");
    };
    assert_eq!(with(first, &[1, 2, 3, 4, 7, 6], &no_arrivals()), got);
}

#[test]
fn a_fork_stands_right_after_its_source() {
    let got = with(lead_and(&[2, 3, 4]), &[1, 2, 3, 4, 5], &arrived(5, 2));
    assert_eq!(got, Shape::Custom(lead_and(&[2, 5, 3, 4])));
    // Its source in the lead's group: it halves the source's tile.
    let tree = split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]);
    assert_eq!(
        with(tree, &[1, 2, 5], &arrived(5, 2)),
        Shape::Custom(split(
            Axis::Across,
            vec![(3.0, leaf(1)), (2.0, column(&[(1.0, 2), (1.0, 5)]))],
        ))
    );
}

#[test]
fn a_fork_of_the_lead_stands_by_the_general_rule() {
    let got = with(lead_and(&[2, 3, 4]), &[1, 2, 3, 4, 5], &arrived(5, 1));
    assert_eq!(got, Shape::Custom(lead_and(&[2, 3, 4, 5])));
}

#[test]
fn a_fork_whose_source_has_no_place_stands_by_the_general_rule() {
    for source in [9, 5] {
        let got = with(lead_and(&[2, 3, 4]), &[1, 2, 3, 4, 5], &arrived(5, source));
        assert_eq!(
            got,
            Shape::Custom(lead_and(&[2, 3, 4, 5])),
            "source {source}"
        );
    }
}

#[test]
fn a_tile_is_too_small_under_twenty_columns_or_two_rows() {
    let grid = |cols, rows| Grid { cols, rows };
    assert!(!is_small(grid(20, 2)), "twenty by two is not too small");
    assert!(is_small(grid(19, 2)), "nineteen columns is too small");
    assert!(is_small(grid(20, 1)), "one row is too small");
    assert!(!is_small(grid(21, 3)));
}

#[test]
fn a_newcomer_that_would_make_a_tile_too_small_halves_the_largest_but_the_lead_s() {
    // Six observers hold 35 × 2 at 800 × 500; a seventh in the column would
    // leave them a row each. The first of the equals is halved instead.
    let six = [2, 3, 4, 5, 6, 7];
    let got = with(lead_and(&six), &[1, 2, 3, 4, 5, 6, 7, 8], &no_arrivals());
    let halved = split(Axis::Across, vec![(1.0, leaf(2)), (1.0, leaf(8))]);
    let column = split(
        Axis::Down,
        std::iter::once((1.0, halved))
            .chain([3, 4, 5, 6, 7].map(|id| (1.0, leaf(id))))
            .collect(),
    );
    assert_eq!(
        got,
        Shape::Custom(split(Axis::Across, vec![(3.0, leaf(1)), (2.0, column)]))
    );
}

#[test]
fn a_newcomer_that_would_make_tiles_too_narrow_halves_the_largest_but_the_lead_s() {
    // The lead over a row of four of 22 columns at 800 × 500; a fifth in
    // the row would leave them 17. The first of the equals is halved, down.
    let tree = split(Axis::Down, vec![(1.0, leaf(1)), (1.0, row(&[2, 3, 4, 5]))]);
    let got = with(tree, &[1, 2, 3, 4, 5, 6], &no_arrivals());
    let halved = split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(6))]);
    let row = split(
        Axis::Across,
        std::iter::once((1.0, halved))
            .chain([3, 4, 5].map(|id| (1.0, leaf(id))))
            .collect(),
    );
    assert_eq!(
        got,
        Shape::Custom(split(Axis::Down, vec![(1.0, leaf(1)), (1.0, row)]))
    );
}

#[test]
fn a_newcomer_too_small_anyway_halves_the_largest_tile_not_the_first() {
    // The third observer weighs three: the largest but the lead's.
    let tree = split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (
                2.0,
                column(&[(1.0, 2), (3.0, 3), (1.0, 4), (1.0, 5), (1.0, 6), (1.0, 7)]),
            ),
        ],
    );
    let got = with(tree, &[1, 2, 3, 4, 5, 6, 7, 8], &no_arrivals());
    let Shape::Custom(got) = got else {
        panic!("still the person's: {got:?}");
    };
    assert_eq!(got.places(), [1, 2, 3, 8, 4, 5, 6, 7].map(PaneId));
    assert_eq!(
        got.group_of(PaneId(8)),
        Some(&split(Axis::Across, vec![(1.0, leaf(3)), (1.0, leaf(8))]))
    );
}

#[test]
fn a_newcomer_that_would_shrink_a_neighbour_too_small_halves_the_largest_but_the_lead_s() {
    // 2 holds 35 × 3 at 800 × 500 over 3 at four times its height. The
    // newcomer after 3 would hold a tile of its own large enough, and leave
    // 2 a row: 3, the largest but the lead's, is halved across instead.
    let tree = split(
        Axis::Across,
        vec![(3.0, leaf(1)), (2.0, column(&[(1.0, 2), (4.0, 3)]))],
    );
    let panes = [1, 2, 3].map(PaneId);
    let before = grids_at_reference(&AT, &Shape::Custom(tree.clone()), &panes);
    assert_eq!(before[&PaneId(2)], Grid { cols: 35, rows: 3 });
    let mut general = tree.clone();
    general.stand_beside(PaneId(3), PaneId(4), Side::After);
    let shrunk = grids_at_reference(&AT, &Shape::Custom(general), &[1, 2, 3, 4].map(PaneId));
    let (two, four) = (shrunk[&PaneId(2)], shrunk[&PaneId(4)]);
    assert!(two.rows < 2, "by the general rule 2 holds {two:?}");
    assert!(four.cols >= 20 && four.rows >= 2, "and 4 {four:?}");

    let halved = split(Axis::Across, vec![(1.0, leaf(3)), (1.0, leaf(4))]);
    assert_eq!(
        with(tree, &[1, 2, 3, 4], &no_arrivals()),
        Shape::Custom(split(
            Axis::Across,
            vec![
                (3.0, leaf(1)),
                (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (4.0, halved)])),
            ],
        ))
    );
}

/// `ids` as a row across, each weighing 1.
fn row(ids: &[u64]) -> Tree {
    split(
        Axis::Across,
        ids.iter().map(|&id| (1.0, leaf(id))).collect(),
    )
}

/// The lead on the left at 3 to 2, `lines` down on the right, each as tall
/// as the next.
fn lead_and_lines(lines: Vec<Tree>) -> Tree {
    let lines = lines.into_iter().map(|line| (1.0, line)).collect();
    split(
        Axis::Across,
        vec![(3.0, leaf(1)), (2.0, split(Axis::Down, lines))],
    )
}

#[test]
fn focus_reflows_as_the_team_grows_and_when_members_leave_the_middle() {
    for at in [None, Some(&AT)] {
        let mut ids: Vec<u64> = (1..=16).collect();
        let mut shape = Shape::Custom(focused(1));
        let mut reflow = |ids: &[u64]| {
            shape = reconcile(&shape, &members(ids, Some(1)), &no_arrivals(), at);
            let panes: Vec<_> = ids.iter().copied().map(PaneId).collect();
            assert_eq!(
                shape,
                Shape::Custom(lead_others(PaneId(1), &panes)),
                "{ids:?}"
            );
        };
        for n in 2..=ids.len() {
            reflow(&ids[..n]);
        }
        while ids.len() > 1 {
            ids.remove(ids.len() / 2);
            reflow(&ids);
        }
    }
}

#[test]
fn focus_reflows_when_its_resized_divider_disappears_and_keeps_it_while_it_survives() {
    let resized = split(Axis::Across, vec![(1.25, leaf(2)), (0.75, leaf(3))]);
    let rows = [resized, row(&[4, 5]), row(&[6, 7]), row(&[8, 9])];
    let others = split(
        Axis::Down,
        rows.into_iter().map(|tree| (1.0, tree)).collect(),
    );
    let tree = split(Axis::Across, vec![(0.6, focused(1)), (0.4, others)]);

    let without_three = [1, 2, 4, 5, 6, 7, 8, 9];
    assert_eq!(
        with(tree.clone(), &without_three, &no_arrivals()),
        Shape::Custom(lead_others(PaneId(1), &without_three.map(PaneId)))
    );
    let kept = tree.keep(&|pane| pane != PaneId(5)).unwrap();
    assert_eq!(
        with(tree, &[1, 2, 3, 4, 6, 7, 8, 9], &no_arrivals()),
        Shape::Custom(kept)
    );
}

#[test]
fn a_newcomer_to_focus_on_a_member_that_is_not_the_lead_leaves_its_tile_whole() {
    let ids: Vec<u64> = (1..=8).collect();
    let team = members(&ids, Some(1));
    let panes: Vec<_> = ids.into_iter().map(PaneId).collect();
    let was = Shape::Custom(lead_others(PaneId(2), &panes[..7]));
    // A fork of the selected pane follows the newest neighbour.
    let got = reconcile(&was, &team, &arrived(8, 2), Some(&AT));
    assert_eq!(got, Shape::Custom(lead_others(PaneId(2), &panes)));
}

#[test]
fn with_focus_s_pane_gone_the_lead_s_place_is_held_again() {
    // 1, the lead, over 3 and 4 beside Focus on 2: 2 leaves, 5 comes.
    let column = split(Axis::Down, [1, 3, 4].map(|id| (1.0, leaf(id))).into());
    let tree = split(Axis::Across, vec![(0.6, focused(2)), (0.4, column)]);
    let halved = split(Axis::Across, vec![(1.0, leaf(4)), (1.0, leaf(5))]);
    assert_eq!(
        with(tree, &[1, 3, 4, 5], &no_arrivals()),
        Shape::Custom(split(
            Axis::Down,
            vec![(1.0, leaf(1)), (1.0, leaf(3)), (1.0, halved)]
        ))
    );
}

#[test]
fn a_newcomer_halves_the_largest_when_a_line_of_its_own_leaves_a_smaller_tile() {
    // Six lines of two rows each; a seventh would leave them a row each.
    let lines = |second: Tree| {
        let rest = [4, 5, 6, 7].map(leaf);
        lead_and_lines([row(&[2, 8]), second].into_iter().chain(rest).collect())
    };
    let ids: Vec<u64> = (1..=9).collect();
    assert_eq!(
        with(lines(leaf(3)), &ids, &no_arrivals()),
        Shape::Custom(lines(row(&[3, 9])))
    );
}

#[test]
fn a_newcomer_halves_a_tall_line_though_small_tiles_it_leaves_alone_stand_below() {
    // Focus of nine, the first line of the others dragged to six times the
    // height of the rest: half of it is more room than a line of its own.
    let lines = |first: Tree| {
        let rest = [row(&[4, 5]), row(&[6, 7]), row(&[8, 9])].map(|line| (1.0, line));
        let lines = std::iter::once((6.0, first)).chain(rest).collect();
        split(
            Axis::Across,
            vec![(0.6, focused(1)), (0.4, split(Axis::Down, lines))],
        )
    };
    let halved = split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(10))]);
    let first = split(Axis::Across, vec![(1.0, halved), (1.0, leaf(3))]);
    let ids: Vec<u64> = (1..=10).collect();
    assert_eq!(
        with(lines(row(&[2, 3])), &ids, &no_arrivals()),
        Shape::Custom(lines(first))
    );
}

#[test]
fn a_newcomer_takes_no_line_of_its_own_while_halving_the_largest_makes_no_tile_too_small() {
    // 2 was dragged down to a row, so a line of its own as tall as the
    // four's would leave as much room as half of one of them, which fits.
    let over = |line: Tree| split(Axis::Down, vec![(0.05, leaf(2)), (1.0, line)]);
    let halved = split(Axis::Down, vec![(1.0, leaf(3)), (1.0, leaf(7))]);
    let line = std::iter::once(halved).chain([4, 5, 6].map(leaf));
    let got = reconcile(
        &Shape::Custom(over(row(&[3, 4, 5, 6]))),
        &members(&[2, 3, 4, 5, 6, 7], None),
        &no_arrivals(),
        Some(&AT),
    );
    let line = split(Axis::Across, line.map(|tree| (1.0, tree)).collect());
    assert_eq!(got, Shape::Custom(over(line)));
}

#[test]
fn a_fork_stays_by_its_source_though_tiles_get_too_small() {
    let six = [2, 3, 4, 5, 6, 7];
    let got = with(lead_and(&six), &[1, 2, 3, 4, 5, 6, 7, 8], &arrived(8, 4));
    assert_eq!(got, Shape::Custom(lead_and(&[2, 3, 4, 8, 5, 6, 7])));
}

#[test]
fn with_no_cell_or_chrome_to_judge_by_a_newcomer_stands_by_the_general_rule() {
    let six = [2, 3, 4, 5, 6, 7];
    let got = reconcile(
        &Shape::Custom(lead_and(&six)),
        &members(&[1, 2, 3, 4, 5, 6, 7, 8], Some(1)),
        &no_arrivals(),
        None,
    );
    assert_eq!(got, Shape::Custom(lead_and(&[2, 3, 4, 5, 6, 7, 8])));
}

/// A team drawn: a tree over `n` panes, a lead among them or none, those
/// who leave, newcomers numbered past them standing in the deck where drawn,
/// and forks among the newcomers after a source drawn.
struct Team {
    tree: Tree,
    /// Who stays, in the deck's order.
    stays: Vec<Member>,
    /// Who stays and who came, in the deck's order.
    members: Vec<Member>,
    arrivals: BTreeMap<PaneId, PaneId>,
}

fn team(n: u64, seed: u64, leaves: &[bool], newcomers: u64) -> Team {
    let mut seeded = Seeded(seed);
    let places: Vec<PaneId> = seeded.shuffled(&(1..=n).map(PaneId).collect::<Vec<_>>());
    let tree = if n == 1 {
        focused(places[0].0)
    } else {
        tree_of(&places, &mut seeded)
    };
    let lead = (seeded.below(4) != 0).then(|| places[seeded.below(places.len())]);
    let member = |pane: PaneId| Member {
        pane,
        lead: Some(pane) == lead,
    };
    let staying: Vec<PaneId> = places
        .iter()
        .zip(leaves.iter().chain(std::iter::repeat(&false)))
        .filter(|(_, leaves)| !**leaves)
        .map(|(pane, _)| *pane)
        .collect();
    let deck = seeded.shuffled(&staying);
    let stays: Vec<Member> = deck.iter().copied().map(member).collect();
    let mut members = stays.clone();
    let mut arrivals = BTreeMap::new();
    for id in (n + 1..=n + newcomers).map(PaneId) {
        let at = seeded.below(members.len() + 1);
        members.insert(at, member(id));
        if seeded.below(2) == 0 {
            let sources: Vec<PaneId> = places
                .iter()
                .copied()
                .chain((n + 1..id.0).map(PaneId))
                .collect();
            arrivals.insert(id, sources[seeded.below(sources.len())]);
        }
    }
    Team {
        tree,
        stays,
        members,
        arrivals,
    }
}

/// Where `pane`'s tile stands at the reference stage, in the frame of the
/// team of `members` in `shape`, every member on a tile.
fn spot_at_reference(shape: &Shape, members: &[Member], pane: PaneId) -> Option<[f64; 4]> {
    let ask = FrameAsk {
        team: TeamId("team-1".into()),
        members: members.iter().map(|member| member.pane).collect(),
        view: StageView {
            hidden: Vec::new(),
            maximized: None,
        },
    };
    let laid = frame(&AT.chrome, &ask, shape);
    let stage = AT.stage();
    let at = laid.tiles.iter().position(|tile| tile.pane == pane)?;
    Some(boxes(&laid, stage.width, stage.height)[at])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Reconciled again with the same members, a shape stays as it is, to
    /// the bit: weights are copied, never computed.
    #[test]
    fn reconciling_twice_is_reconciling_once(
        n in 2u64..=8,
        seed in any::<u64>(),
        leaves in vec(any::<bool>(), 8),
        newcomers in 0u64..=4,
        judged in any::<bool>(),
    ) {
        let team = team(n, seed, &leaves, newcomers);
        let at = judged.then_some(&AT);
        let once = reconcile(&Shape::Custom(team.tree), &team.members, &team.arrivals, at);
        let twice = reconcile(&once, &team.members, &team.arrivals, at);
        prop_assert_eq!(twice, once);
    }

    /// Newcomers stand the same at once or one by one in the deck's order,
    /// including when they join a lone focused pane.
    #[test]
    fn a_batch_of_newcomers_stands_as_one_by_one(
        n in 1u64..=8,
        seed in any::<u64>(),
        leaves in vec(any::<bool>(), 8),
        newcomers in 1u64..=7,
        judged in any::<bool>(),
    ) {
        let team = team(n, seed, &leaves, newcomers);
        let at = judged.then_some(&AT);
        let came: Vec<PaneId> = team
            .members
            .iter()
            .map(|member| member.pane)
            .filter(|pane| pane.0 > n)
            .collect();
        let shape = Shape::Custom(team.tree);
        let mut one_by_one = reconcile(&shape, &team.stays, &team.arrivals, at);
        for later in (1..=came.len()).map(|count| &came[count..]) {
            let members: Vec<Member> = team
                .members
                .iter()
                .copied()
                .filter(|member| !later.contains(&member.pane))
                .collect();
            one_by_one = reconcile(&one_by_one, &members, &team.arrivals, at);
        }
        prop_assert_eq!(one_by_one, reconcile(&shape, &team.members, &team.arrivals, at));
    }

    /// No newcomer moves the lead's tile at the reference: each, standing
    /// in the person's arrangement, leaves the lead where it stood.
    #[test]
    fn no_newcomer_moves_the_lead(
        n in 2u64..=8,
        seed in any::<u64>(),
        leaves in vec(any::<bool>(), 8),
        newcomers in 1u64..=4,
        judged in any::<bool>(),
    ) {
        let mut team = team(n, seed, &leaves, newcomers);
        let at = judged.then_some(&AT);
        prop_assume!(!team.stays.is_empty());
        // A lead among those who stay: the one drawn, or the first in the
        // deck.
        let lead = match team.stays.iter().find(|member| member.lead) {
            Some(member) => member.pane,
            None => team.stays[0].pane,
        };
        for member in team.stays.iter_mut().chain(team.members.iter_mut()) {
            member.lead = member.pane == lead;
        }
        let shape = Shape::Custom(team.tree);
        let came: Vec<PaneId> = team
            .members
            .iter()
            .map(|member| member.pane)
            .filter(|pane| pane.0 > n)
            .collect();
        // The team with the first `k` newcomers in the deck come, and its
        // shape: newcomers stand one at a time.
        let with_first = |k: usize| {
            let members: Vec<Member> = team
                .members
                .iter()
                .copied()
                .filter(|member| !came[k..].contains(&member.pane))
                .collect();
            let shape = reconcile(&shape, &members, &team.arrivals, at);
            (members, shape)
        };
        for k in 0..came.len() {
            let (before, was) = with_first(k);
            if !matches!(was, Shape::Custom(_)) {
                continue;
            }
            let (after, is) = with_first(k + 1);
            let stood = spot_at_reference(&was, &before, lead).expect("the lead stays");
            let stands = spot_at_reference(&is, &after, lead).expect("the lead stays");
            for (b, a) in stood.iter().zip(&stands) {
                prop_assert!((b - a).abs() <= EPSILON, "{:?} against {:?}: {:?} then {:?}", stood, stands, was, is);
            }
        }
    }
}
