use std::sync::Arc;

use super::super::{
    assert_same_rows_from, fragment_stores, fragment_stores_with, line_texts, scanned,
};
use super::{assert_same_reading, RESERVE};
use crate::lines::block::tests::{
    held_lines_len, held_start, index_owners, packed_bytes, packed_owner, recorded_index_ptr,
    recorded_of,
};
use crate::lines::tests::printed;
use crate::lines::LineStore;
use crate::Row;

fn edge_text(number: u64) -> String {
    let phase = usize::try_from(number % 4).expect("row phase fits");
    format!("{number:03}{}", "x".repeat(2 * phase + 1))
}

fn edge_line(number: u64) -> Vec<Row> {
    let rows = printed(edge_text(number).as_bytes(), 2, 20);
    let height = 2 + usize::try_from(number % 4).expect("row phase fits");
    assert_eq!(rows.len(), height, "line {number}");
    rows
}

fn edge_store() -> LineStore {
    let mut store = LineStore::new(usize::MAX, 2);
    for number in 0..256 {
        let rows = edge_line(number);
        let arrival = u32::try_from(rows.len()).expect("line height fits");
        store.push(&rows, number, Some(arrival));
    }
    assert_eq!(store.lines(), 256);
    store
}

fn edge_fragment_stores() -> (LineStore, LineStore) {
    fragment_stores_with(edge_store(), edge_store(), |number| {
        let rows = edge_line(number);
        let arrival = u32::try_from(rows.len()).expect("line height fits");
        (rows, arrival)
    })
}

fn assert_same_at_width(
    left: &mut LineStore,
    right: &mut LineStore,
    width: usize,
    expected: &[(u64, String)],
) {
    assert_eq!(left.rows_at(width), right.rows_at(width));
    assert_same_rows_from(left, right, width);
    for line in [9, 10, 11, 15, 20, 21, 29, 30, 31, 35, 40, 41] {
        for sub in [0, 1, 3, 7] {
            assert_eq!(
                left.index_of(line, sub, width),
                right.index_of(line, sub, width),
                "index_of line {line} row {sub} at width {width}"
            );
        }
    }
    assert_eq!(line_texts(left, width), expected);
    assert_eq!(line_texts(right, width), expected);
    assert_eq!(scanned(left), expected);
    assert_eq!(scanned(right), expected);
}

#[test]
fn two_fragments_keep_offsets_across_width_changes() {
    let (mut accepted, mut plain) = edge_fragment_stores();
    let expected: Vec<(u64, String)> = (10..=20)
        .chain(30..=40)
        .map(|number| (number, edge_text(number)))
        .collect();

    assert_eq!(accepted.blocks.len(), 2);
    let first = &accepted.blocks[0];
    let second = &accepted.blocks[1];
    assert_eq!((first.base, first.front, first.end), (0, 10, 21));
    assert_eq!((second.base, second.front, second.end), (0, 30, 41));
    assert_eq!((first.rows, second.rows), (39, 39));
    let first_arrival: u64 = (first.front..first.end)
        .map(|index| u64::from(first.arrival(index)))
        .sum();
    let second_arrival: u64 = (second.front..second.end)
        .map(|index| u64::from(second.arrival(index)))
        .sum();
    assert_eq!((first_arrival, second_arrival), (39, 39));
    assert_eq!(accepted.arrival(), 78);
    assert_eq!(accepted.rows_at(2), 78);
    assert_eq!((first.rows(10), first.rows(20)), (4, 2));
    assert_eq!((second.rows(30), second.rows(40)), (4, 2));
    for number in [9, 21, 29, 41] {
        assert!(!accepted.holds(number), "line {number} is absent");
        assert!(!plain.holds(number), "line {number} is absent");
    }
    assert_same_reading(&mut accepted, &mut plain, 2, &expected);
    assert_same_at_width(&mut accepted, &mut plain, 2, &expected);
    accepted
        .check()
        .expect("the width 2 fragment store is valid");
    plain.check().expect("the width 2 plain store is valid");

    accepted.set_width(5);
    plain.set_width(5);
    assert_eq!(accepted.rows_at(5), 38);
    assert_eq!(plain.rows_at(5), 38);
    assert_eq!((accepted.blocks[0].rows, accepted.blocks[1].rows), (19, 19));
    assert_eq!(accepted.arrival(), 78);
    assert_eq!(plain.arrival(), 78);
    assert_same_at_width(&mut accepted, &mut plain, 5, &expected);
    accepted
        .check()
        .expect("the width 5 fragment store is valid");
    plain.check().expect("the width 5 plain store is valid");

    accepted.set_width(2);
    plain.set_width(2);
    assert_eq!(accepted.rows_at(2), 78);
    assert_eq!(plain.rows_at(2), 78);
    assert_eq!((accepted.blocks[0].rows, accepted.blocks[1].rows), (39, 39));
    assert_eq!(accepted.arrival(), 78);
    assert_eq!(plain.arrival(), 78);
    assert_same_at_width(&mut accepted, &mut plain, 2, &expected);
    accepted
        .check()
        .expect("the returned width 2 fragment store is valid");
    plain
        .check()
        .expect("the returned width 2 plain store is valid");
}

#[test]
fn two_nonsibling_fragments_read_like_plain_history() {
    let (mut accepted, mut plain) = fragment_stores();
    let expected: Vec<(u64, String)> = (10..=20)
        .chain(30..=40)
        .map(|number| (number, format!("{number:03}abcde")))
        .collect();

    assert_same_reading(&mut accepted, &mut plain, 2, &expected);

    assert_eq!(accepted.blocks.len(), 2);
    let first = &accepted.blocks[0];
    let second = &accepted.blocks[1];
    assert_eq!((first.base, first.front, first.end), (0, 10, 21));
    assert_eq!((second.base, second.front, second.end), (0, 30, 41));
    assert_eq!(first.made, second.made);
    assert_eq!(held_start(first), Some(10));
    assert_eq!(held_start(second), Some(30));
    assert_eq!(held_lines_len(first), Some(11));
    assert_eq!(held_lines_len(second), Some(11));

    for block in [first, second] {
        let arrival: u64 = (block.front..block.end)
            .map(|index| u64::from(block.arrival(index)))
            .sum();
        assert_eq!(block.rows, 44);
        assert_eq!(arrival, 22);
        let record = recorded_of(block).expect("the fragment has its record");
        assert_eq!(record.descriptor.id, RESERVE.id);
    }
    assert_eq!(accepted.first(), Some(10));
    assert_eq!(accepted.lines(), 22);
    assert_eq!(accepted.arrival(), 44);
    assert_eq!(accepted.rows_at(2), 88);
    for number in 21..=29 {
        assert!(!accepted.holds(number), "line {number} is absent");
        assert!(!plain.holds(number), "line {number} is absent");
    }

    assert_eq!(recorded_index_ptr(first), recorded_index_ptr(second));
    assert!(recorded_index_ptr(first).is_some());
    assert_eq!(index_owners(first), Some(2));
    assert_eq!(index_owners(second), Some(2));
    let first_packed = packed_owner(first).expect("first packed owner");
    let second_packed = packed_owner(second).expect("second packed owner");
    assert!(Arc::ptr_eq(first_packed, second_packed));
    assert_eq!(Arc::strong_count(first_packed), 2);
    assert_eq!(Arc::strong_count(second_packed), 2);
    assert_eq!(
        packed_bytes(first).expect("first packed bytes").as_ptr(),
        packed_bytes(second).expect("second packed bytes").as_ptr()
    );

    assert!(accepted.take_spill_job(RESERVE, 0).is_none());
    accepted.check().expect("the fragment store is valid");
    plain.check().expect("the plain twin is valid");
}
