use super::Taken;
use crate::lines::Weight;

fn weight(rows: u32) -> Weight {
    Weight {
        rows,
        hash: u64::from(rows) << 32,
    }
}

/// Weights for lines 5, 6 and 9.
fn taken() -> Taken {
    let mut taken = Taken::default();
    taken.put_above(vec![(9, weight(9))]);
    taken.put_above(vec![(5, weight(5)), (6, weight(6))]);
    taken
}

#[test]
fn a_line_leaves_with_its_weight_once_and_drops_those_before_it() {
    let mut taken = taken();
    assert_eq!(taken.leave(4), None, "a line above them all");
    assert_eq!(taken.leave(6), Some(weight(6)));
    assert_eq!(taken.leave(6), None, "gone with the line");
    assert_eq!(taken.leave(7), None, "a line that has none");
    assert_eq!(taken.leave(9), Some(weight(9)), "a later one waited");
    assert!(taken.0.is_empty());
}

#[test]
fn the_first_line_s_weight_is_told_and_kept() {
    let mut taken = taken();
    assert_eq!(taken.first(6), None, "not the first");
    assert_eq!(taken.first(5), Some(weight(5)));
    assert_eq!(taken.leave(5), Some(weight(5)), "it is here still");
}

#[test]
fn new_numbers_move_the_weights_both_ways_and_drop_the_lines_that_left() {
    let mut taken = taken();
    taken.renumber(6, 8);
    assert_eq!(taken.0, [(8, weight(6)), (11, weight(9))]);
    taken.renumber(8, 3);
    assert_eq!(taken.0, [(3, weight(6)), (6, weight(9))]);
}

#[test]
fn only_the_ring_s_lines_keep_a_weight() {
    let mut taken = taken();
    taken.cut(9);
    assert_eq!(taken.0, [(5, weight(5)), (6, weight(6))]);
    taken.clear();
    assert!(taken.0.is_empty());
}
