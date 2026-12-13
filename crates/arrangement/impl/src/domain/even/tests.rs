use super::rows;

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
