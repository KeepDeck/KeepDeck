use std::sync::Arc;

use super::super::super::body;
use super::super::{
    assert_same_rows, assert_same_rows_from, cached, close_reprint, fragment_stores,
    fragment_stores_with, line_texts, reference_line, scanned, scanned_toward,
};
use super::{assert_same_reading, confirm_record, RESERVE};
use crate::lines::block::tests::{
    held_lines_len, held_start, index_owners, packed_bytes, packed_owner, recorded_index_ptr,
    recorded_of,
};
use crate::lines::block::{Block, Builder, Input};
use crate::lines::pack::Unpacked;
use crate::lines::tests::{pack_all, printed, with_background};
use crate::lines::{Closed, LineNo, LineStore, Toward};
use crate::{Row, RowId, TermColor};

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
    assert_eq!(
        left.rows_at(width).expect("the body is available"),
        right.rows_at(width).expect("the body is available")
    );
    assert_same_rows_from(left, right, width);
    for line in [9, 10, 11, 15, 20, 21, 29, 30, 31, 35, 40, 41] {
        for sub in [0, 1, 3, 7] {
            assert_eq!(
                left.index_of(line, sub, width)
                    .expect("the body is available"),
                right
                    .index_of(line, sub, width)
                    .expect("the body is available"),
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
    assert_eq!(accepted.rows_at(2).expect("the body is available"), 78);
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

    accepted.set_width(5).expect("the body is available");
    plain.set_width(5).expect("the body is available");
    assert_eq!(accepted.rows_at(5).expect("the body is available"), 38);
    assert_eq!(plain.rows_at(5).expect("the body is available"), 38);
    assert_eq!((accepted.blocks[0].rows, accepted.blocks[1].rows), (19, 19));
    assert_eq!(accepted.arrival(), 78);
    assert_eq!(plain.arrival(), 78);
    assert_same_at_width(&mut accepted, &mut plain, 5, &expected);
    accepted
        .check()
        .expect("the width 5 fragment store is valid");
    plain.check().expect("the width 5 plain store is valid");

    accepted.set_width(2).expect("the body is available");
    plain.set_width(2).expect("the body is available");
    assert_eq!(accepted.rows_at(2).expect("the body is available"), 78);
    assert_eq!(plain.rows_at(2).expect("the body is available"), 78);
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
fn equal_hash_changed_gap_style_keeps_original_fragment_cells() {
    let original = printed("abc\x1b[44m中\x1b[0md".as_bytes(), 4, 8);
    assert_eq!(original.len(), 2);
    let gap = &original[0].cells()[3];
    assert!(!gap.has_content());
    assert_ne!(gap.bg(), TermColor::Default);
    let mut reprint = original.clone();
    reprint[0].cells_mut()[3] = with_background(gap, TermColor::Rgb { r: 1, g: 2, b: 3 });
    assert_ne!(reprint[0].cells()[3].bg(), gap.bg());
    assert_ne!(reprint[0].cells()[3], *gap);

    let mut original_builder = Builder::default();
    let original_header = original_builder.push(Input::Rows(&original, None));
    let mut reprint_builder = Builder::default();
    let reprint_header = reprint_builder.push(Input::Rows(&reprint, None));
    assert_eq!(original_header.hash, reprint_header.hash);

    let middle = printed(b"middle", 4, 20);
    let tail = printed(b"tail", 4, 20);
    let build = || {
        let mut store = LineStore::new(usize::MAX, 4);
        for (number, rows) in [&original, &middle, &tail].into_iter().enumerate() {
            let arrival = u32::try_from(rows.len()).expect("line height fits");
            store.push(rows, number as u64, Some(arrival));
        }
        store.blocks[0].close();
        store
    };
    let mut plain = build();
    let mut accepted = build();
    confirm_record(&mut accepted);
    assert!(recorded_of(&accepted.blocks[0]).is_some());
    assert!(recorded_of(&plain.blocks[0]).is_none());

    for store in [&mut plain, &mut accepted] {
        store.set_aside(3);
        let arrival = u32::try_from(reprint.len()).expect("reprint height fits");
        store.push(&reprint, 3, Some(arrival));
        let arrival = u32::try_from(tail.len()).expect("tail height fits");
        store.push(&tail, 4, Some(arrival));
        assert_eq!(
            store.close_frame(10),
            Closed::Matched {
                next: 3,
                changed: Vec::new(),
            }
        );
    }

    assert_eq!(accepted.blocks.len(), 2);
    assert!(recorded_of(&accepted.blocks[0]).is_some());
    assert!(recorded_of(&accepted.blocks[1]).is_some());
    assert!(accepted.holds(0));
    assert!(!accepted.holds(1));
    assert!(accepted.holds(2));
    assert!(!accepted.holds(3));
    assert_same_rows_from(&accepted, &plain, 4);

    fn first_rows(store: &mut LineStore) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut starts = Vec::new();
        let mut walk = store.rows_from(0, 4).expect("the body is available");
        assert!(walk
            .next_line(&mut rows, &mut starts)
            .expect("the body is available")
            .is_some());
        rows
    }

    let accepted_rows = first_rows(&mut accepted);
    let plain_rows = first_rows(&mut plain);
    assert_same_rows(&accepted_rows, &original, "the fragment keeps the rows");
    assert_same_rows(&plain_rows, &original, "the plain twin keeps the rows");
    let kept_gap = &accepted_rows[0].cells()[3];
    let plain_gap = &plain_rows[0].cells()[3];
    let reprint_gap = &reprint[0].cells()[3];
    assert_eq!(kept_gap, gap);
    assert_eq!(plain_gap, gap);
    assert_eq!(kept_gap, plain_gap);
    assert_eq!(kept_gap.bg(), gap.bg());
    assert_ne!(kept_gap.bg(), reprint_gap.bg());
    assert_ne!(kept_gap, reprint_gap);
    accepted.check().expect("the GAP fragment store is valid");
    plain.check().expect("the GAP plain store is valid");
}

#[test]
fn second_ed3_splits_a_fragment_with_the_same_index() {
    let (mut accepted, mut plain) = fragment_stores();
    let made = accepted.blocks[0].made;
    let index_at = recorded_index_ptr(&accepted.blocks[0]).expect("recorded index");
    assert_eq!(
        (accepted.blocks[0].front, held_start(&accepted.blocks[0])),
        (10, Some(10))
    );

    let numbers = [12, 13, 14, 17, 18, 19];
    let mut reprint = |number| (reference_line(number), 2);
    close_reprint(&mut accepted, &numbers, &mut reprint);
    close_reprint(&mut plain, &numbers, &mut reprint);

    assert_eq!(accepted.blocks.len(), 2);
    let first = &accepted.blocks[0];
    let second = &accepted.blocks[1];
    assert_eq!((first.base, first.front, first.end), (0, 12, 15));
    assert_eq!((second.base, second.front, second.end), (0, 17, 20));
    assert_eq!((first.made, second.made), (made, made));
    assert_eq!(held_start(first), Some(12));
    assert_eq!(held_start(second), Some(17));
    assert_eq!(held_lines_len(first), Some(3));
    assert_eq!(held_lines_len(second), Some(3));
    assert_eq!(recorded_index_ptr(first), Some(index_at));
    assert_eq!(recorded_index_ptr(second), Some(index_at));
    assert_eq!(index_owners(first), Some(2));
    assert_eq!(index_owners(second), Some(2));
    assert_eq!((first.rows, second.rows), (12, 12));
    assert_eq!(accepted.arrival(), 12);

    let expected: Vec<(u64, String)> = (12..=14)
        .chain(17..=19)
        .map(|number| (number, format!("{number:03}abcde")))
        .collect();
    assert_same_reading(&mut accepted, &mut plain, 2, &expected);
    accepted
        .check()
        .expect("the resplit fragment store is valid");
    plain.check().expect("the resplit plain store is valid");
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
    assert_eq!(accepted.rows_at(2).expect("the body is available"), 88);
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

/// Lines `indices` of `block` read from its body: their numbers and texts.
fn body_texts(block: &Block, bytes: &Unpacked<'_>, indices: &[usize]) -> Vec<(u64, String)> {
    let view = bytes.view();
    let text = |index| body::line(block, &view, None, index).0.text.to_string();
    indices
        .iter()
        .map(|&index| (block.number(index), text(index)))
        .collect()
}

/// Line `number` as a walk of rows begun at it gives it: its number and text.
fn walked_text(store: &LineStore, number: u64) -> (u64, String) {
    let top = RowId {
        line: LineNo(number),
        sub: 0,
    };
    let (mut rows, mut starts) = (Vec::new(), Vec::new());
    let (line, _) = store
        .display_from(top, 2)
        .expect("the line is held")
        .next_line(&mut rows, &mut starts)
        .expect("the body is available")
        .expect("a line to walk");
    let cells = rows.iter().flat_map(|row| row.cells());
    let text = cells.filter_map(|cell| cell.ascii()).map(char::from);
    (line, text.collect())
}

/// A packed body keeps the lines that left the block, so a held line is found
/// in it by its place in the whole block and not among the lines still held.
#[test]
fn a_packed_block_whose_start_left_reads_each_line_as_its_own_both_ways() {
    let mut store = edge_store();
    pack_all(&mut store);
    let gone: usize = (0..10).map(|number| edge_line(number).len()).sum();
    let arrived = usize::try_from(store.arrival()).expect("the arrival fits");
    store.set_limit(arrived - gone);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!((block.base, block.front, block.end), (0, 10, 256));

    let middle = 133;
    let ways: [(Toward, Vec<usize>); 2] = [
        (Toward::Newer, (middle..256).collect()),
        (Toward::Older, (10..=middle).rev().collect()),
    ];
    let original = |indices: &[usize]| -> Vec<(u64, String)> {
        let numbers = indices.iter().map(|&index| index as u64);
        numbers.map(|number| (number, edge_text(number))).collect()
    };

    for (toward, indices) in &ways {
        let block = &store.blocks[0];
        let bytes = body::peek(&store.cache, block).expect("the body is available");
        let texts = body_texts(block, &bytes, indices);
        assert_eq!(texts, original(indices), "around the cache, {toward:?}");
    }
    assert!(!cached(&store), "a read around the cache leaves it empty");

    for (toward, indices) in &ways {
        let want = original(indices);
        let LineStore { blocks, cache, .. } = &mut store;
        let bytes = body::take(cache, &blocks[0]).expect("the body is available");
        let texts = body_texts(&blocks[0], &bytes, indices);
        assert_eq!(texts, want, "through the cache, {toward:?}");
        assert!(cached(&store), "a read through the cache fills it");

        let block = &store.blocks[0];
        let bytes = body::peek(&store.cache, block).expect("the body is available");
        let texts = body_texts(block, &bytes, indices);
        assert_eq!(texts, want, "from the cache, {toward:?}");

        let scanned = scanned_toward(&mut store, middle as u64, *toward);
        assert_eq!(scanned, want, "scanned, {toward:?}");
        let numbers = indices.iter().map(|&index| index as u64);
        let walked: Vec<_> = numbers.map(|number| walked_text(&store, number)).collect();
        assert_eq!(walked, want, "walked, {toward:?}");
    }
    store.check().expect("the store is valid after the reads");
}
