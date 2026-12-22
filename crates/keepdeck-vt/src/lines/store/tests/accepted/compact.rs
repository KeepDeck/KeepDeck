use super::super::{assert_same_rows, assert_same_rows_from, line_texts};
use super::{confirm_record, RESERVE};
use crate::lines::block::tests::{block_memory, held_start, memory_sizes};
use crate::lines::tests::printed;
use crate::lines::LineStore;

const LINES: usize = 256;

/// The bytes the record's lines take when they are compact.
const COMPACT: usize = 2 * LINES;

/// The same lines, one row or more each at width 8, in a store that has no
/// record of them and in one that keeps them compact.
fn stores(text: impl Fn(usize) -> String) -> [LineStore; 2] {
    let store = || {
        let mut store = LineStore::new(usize::MAX, 8);
        for number in 0..LINES {
            store.push(
                &printed(text(number).as_bytes(), 8, 40),
                number as u64,
                None,
            );
        }
        store
    };
    let [plain, mut accepted] = [store(), store()];
    confirm_record(&mut accepted);
    assert_eq!(held_bytes(&accepted), COMPACT);
    [plain, accepted]
}

fn held_bytes(store: &LineStore) -> usize {
    block_memory(&store.blocks[0]).held_lines
}

fn whole_bytes() -> usize {
    memory_sizes().held_line * LINES
}

/// Every line of the record reads as the plain store's, which kept its rows.
fn assert_same_geometry(plain: &LineStore, accepted: &LineStore, width: usize) {
    plain.check().expect("the plain store is valid");
    accepted.check().expect("the recorded store is valid");
    let (left, right) = (&plain.blocks[0], &accepted.blocks[0]);
    assert_eq!((left.front, left.end), (right.front, right.end));
    for index in left.front..left.end {
        let geometry = |block: &crate::lines::block::Block| (block.shape(index), block.rows(index));
        assert_eq!(geometry(left), geometry(right), "line {index} at {width}");
    }
}

#[test]
fn compact_lines_lay_out_like_plain_ones_there_and_back() {
    // Wide signs start at even cells: only an odd width leaves gaps.
    let [mut plain, mut accepted] = stores(|number| {
        let (wide, narrow) = ("界".repeat(number % 9), "x".repeat(number % 7));
        format!("{number:04}{wide}{narrow}")
    });
    assert_same_geometry(&plain, &accepted, 8);
    // Once a gap has added a row somewhere, the lines stay whole.
    let steps = [
        (6, COMPACT),
        (2, COMPACT),
        (80, COMPACT),
        (8, COMPACT),
        (5, whole_bytes()),
        (3, whole_bytes()),
        (8, whole_bytes()),
    ];
    for (width, bytes) in steps {
        plain.set_width(width).expect("the body is available");
        accepted.set_width(width).expect("the body is available");
        assert_eq!(held_bytes(&accepted), bytes, "at width {width}");
        assert_same_geometry(&plain, &accepted, width);
        assert_same_rows_from(&plain, &accepted, width);
    }
}

/// At width 3 a gap follows each wide sign that another comes after, and adds
/// a row to lines 1 and 2. The cells of each line tell there just the rows the
/// next line takes: lines compared one place off would all seem told by their
/// cells, and line 1 would stay compact with 3 rows for its 4.
#[test]
fn compact_lines_whose_oldest_left_lay_out_by_their_own_cells() {
    let [mut plain, mut accepted] = stores(|number| match number {
        0 => "x".repeat(12),
        1 => "界".repeat(4),
        2 => "界".repeat(3),
        3 => "界".repeat(2),
        _ => "xxxx".to_string(),
    });
    for store in [&mut plain, &mut accepted] {
        // Line 0 alone arrived in two rows.
        store.set_limit(LINES - 1);
        assert_eq!(store.fit(0), 0);
        assert_eq!(store.blocks[0].front, 1);
    }
    assert_eq!(held_start(&accepted.blocks[0]), Some(0));
    assert_eq!(held_bytes(&accepted), COMPACT);

    for store in [&mut plain, &mut accepted] {
        store.set_width(3).expect("the body is available");
    }
    let rows = |index| accepted.blocks[0].rows(index);
    assert_eq!([1, 2, 3, 4].map(rows), [4, 3, 2, 2]);
    assert_eq!(held_bytes(&accepted), whole_bytes());
    assert_same_geometry(&plain, &accepted, 3);
    assert_same_rows_from(&plain, &accepted, 3);
}

#[test]
fn compact_lines_without_units_lay_out_with_their_body_released() {
    let [mut plain, mut accepted] =
        stores(|number| format!("{number:04}{}", "x".repeat(number % 30)));
    assert!(accepted.blocks[0].release_body(RESERVE));
    for width in [3, 80, 8] {
        plain.set_width(width).expect("the body is available");
        accepted.set_width(width).expect("no body is needed");
        assert_eq!(held_bytes(&accepted), COMPACT, "at width {width}");
        assert_same_geometry(&plain, &accepted, width);
    }
}

#[test]
fn a_cut_of_the_last_compact_line_keeps_the_rows_of_every_other() {
    let [mut plain, mut accepted] = stores(|number| format!("{number:03}abcde"));
    for store in [&mut plain, &mut accepted] {
        store.set_width(4).expect("the body is available");
    }
    assert_eq!(held_bytes(&accepted), COMPACT);

    let left = plain.split_last(1).expect("the plain line is cut");
    let right = accepted.split_last(1).expect("the recorded line is cut");
    assert_eq!(left.number, right.number);
    assert_same_rows(&left.rows, &right.rows, "the tail");
    assert_eq!(held_bytes(&accepted), whole_bytes());
    let last = &accepted.blocks[0];
    assert_eq!((last.rows(LINES - 2), last.rows(LINES - 1)), (2, 1));
    assert_same_geometry(&plain, &accepted, 4);
    assert_same_rows_from(&plain, &accepted, 4);

    for store in [&mut plain, &mut accepted] {
        store.set_width(8).expect("the body is available");
        store
            .check()
            .expect("the store is valid after the cut is written");
    }
    assert_eq!(line_texts(&plain, 8), line_texts(&accepted, 8));
    assert_same_rows_from(&plain, &accepted, 8);
}
