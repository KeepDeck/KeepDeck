use std::ops::ControlFlow;

use super::{cached, line_texts};
use crate::lines::block::tests::recorded_of;
use crate::lines::tests::{pack_all, printed};
use crate::lines::{LineStore, Toward};
use crate::record::prepare_spill;
use crate::{Finished, Reserve};

const RESERVE: Reserve = Reserve {
    session: 14,
    generation: 15,
    id: 16,
};

fn reference_store() -> LineStore {
    let mut store = LineStore::new(usize::MAX, 2);
    for number in 0..256 {
        let text = format!("{number:03}abcde");
        let rows = printed(text.as_bytes(), 2, 20);
        assert_eq!(rows.len(), 4, "line {number}");
        store.push(&rows, number, Some(2));
    }
    assert_eq!(store.lines(), 256);
    assert_eq!(store.arrival(), 512);
    assert_eq!(store.rows_at(2), 1024);
    store
}

fn confirm_record(store: &mut LineStore) {
    pack_all(store);
    let job = store
        .take_spill_job(RESERVE, 0)
        .expect("the packed block is eligible");
    let prepared = prepare_spill(&job).expect("prepared spill");
    let receipt = prepared.confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);
}

fn confirmed_store() -> LineStore {
    let mut store = reference_store();
    confirm_record(&mut store);
    store
}

fn expected_lines(start: u64) -> Vec<(u64, String)> {
    (start..=255)
        .map(|number| (number, format!("{number:03}abcde")))
        .collect()
}

fn scanned(store: &mut LineStore) -> Vec<(u64, String)> {
    let mut texts = Vec::new();
    let _ = store.scan(0, Toward::Newer, &mut |line, text| {
        texts.push((line.0, text.text().to_string()));
        ControlFlow::Continue(())
    });
    texts
}

fn assert_same_rows_from(left: &LineStore, right: &LineStore, width: usize) {
    let mut left_rows = Vec::new();
    let mut left_starts = Vec::new();
    let mut right_rows = Vec::new();
    let mut right_starts = Vec::new();
    let mut left_walk = left.rows_from(0, width);
    let mut right_walk = right.rows_from(0, width);
    let (mut left_from, mut right_from) = (0, 0);
    loop {
        let left_next = left_walk.next_line(&mut left_rows, &mut left_starts);
        let right_next = right_walk.next_line(&mut right_rows, &mut right_starts);
        assert_eq!(left_next, right_next, "rows_from next at width {width}");
        assert_eq!(
            left_rows[left_from..].len(),
            right_rows[right_from..].len(),
            "rows_from row count at width {width}"
        );
        for (left_row, right_row) in left_rows[left_from..].iter().zip(&right_rows[right_from..]) {
            assert_eq!(
                left_row.cells(),
                right_row.cells(),
                "row cells at width {width}"
            );
            assert_eq!(
                left_row.wrapped(),
                right_row.wrapped(),
                "row wrapped at width {width}"
            );
        }
        assert_eq!(
            &left_starts[left_from..],
            &right_starts[right_from..],
            "rows_from starts at width {width}"
        );
        left_from = left_rows.len();
        right_from = right_rows.len();
        if left_next.is_none() {
            assert!(right_next.is_none());
            break;
        }
    }
}

fn assert_same_reading(
    left: &mut LineStore,
    right: &mut LineStore,
    width: usize,
    expected: &[(u64, String)],
) {
    assert_eq!(left.first(), right.first());
    assert_eq!(left.lines(), right.lines());
    assert_eq!(left.arrival(), right.arrival());
    for line in 0..=256 {
        assert_eq!(left.holds(line), right.holds(line), "holds {line}");
    }
    for probe_width in [2, 4] {
        assert_eq!(
            left.rows_at(probe_width),
            right.rows_at(probe_width),
            "rows at width {probe_width}"
        );
        assert_same_rows_from(left, right, probe_width);
        for line in [0, 1, 2, 3, 127, 254, 255, 256] {
            for sub in [0, 1, 3, 7] {
                assert_eq!(
                    left.index_of(line, sub, probe_width),
                    right.index_of(line, sub, probe_width),
                    "index of line {line} row {sub} at width {probe_width}"
                );
            }
        }
    }
    assert_eq!(line_texts(left, width), expected);
    assert_eq!(line_texts(right, width), expected);
    assert_eq!(scanned(left), expected);
    assert_eq!(scanned(right), expected);
}

#[test]
fn confirmed_and_plain_stores_read_alike_before_and_after_trim() {
    let mut plain = reference_store();
    let mut accepted = reference_store();
    assert!(recorded_of(&plain.blocks[0]).is_none());
    assert!(recorded_of(&accepted.blocks[0]).is_none());
    confirm_record(&mut accepted);
    assert!(recorded_of(&plain.blocks[0]).is_none());
    let record = recorded_of(&accepted.blocks[0]).expect("the block has its record");
    assert_eq!(record.reserve, RESERVE);
    assert_eq!(record.descriptor.id, RESERVE.id);
    assert_eq!(record.descriptor.base, 0);
    assert_eq!(usize::from(record.descriptor.lines), 256);

    for store in [&plain, &accepted] {
        assert_eq!(store.first(), Some(0));
        assert_eq!(store.lines(), 256);
        assert_eq!(store.arrival(), 512);
        assert_eq!(store.rows_at(2), 1024);
        assert_eq!(store.rows_at(4), 512);
        store.check().expect("the store invariants hold");
    }
    let expected = expected_lines(0);
    assert_same_reading(&mut accepted, &mut plain, 2, &expected);

    accepted.set_width(4);
    plain.set_width(4);
    for store in [&plain, &accepted] {
        assert_eq!(store.first(), Some(0));
        assert_eq!(store.lines(), 256);
        assert_eq!(store.arrival(), 512);
        assert_eq!(store.rows_at(4), 512);
        store.check().expect("the store invariants hold");
    }
    assert_same_reading(&mut accepted, &mut plain, 4, &expected);

    accepted.set_width(2);
    plain.set_width(2);
    for store in [&plain, &accepted] {
        assert_eq!(store.first(), Some(0));
        assert_eq!(store.lines(), 256);
        assert_eq!(store.arrival(), 512);
        assert_eq!(store.rows_at(2), 1024);
        store.check().expect("the store invariants hold");
    }
    assert_same_reading(&mut accepted, &mut plain, 2, &expected);

    accepted.set_limit(509);
    plain.set_limit(509);
    assert_eq!(accepted.fit(0), 0);
    assert_eq!(plain.fit(0), 0);
    let trimmed = expected_lines(2);
    assert_eq!(
        trimmed.first().map(|(n, t)| (*n, t.as_str())),
        Some((2, "002abcde"))
    );
    for store in [&plain, &accepted] {
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 254);
        assert_eq!(store.arrival(), 508);
        assert_eq!(store.rows_at(2), 1016);
        assert_eq!(store.rows_at(4), 508);
        assert!(!store.holds(0));
        assert!(!store.holds(1));
        assert!(store.holds(2));
        assert!(store.holds(255));
        assert!(!store.holds(256));
        store.check().expect("the store invariants hold");
    }
    assert_eq!(accepted.index_of(2, 0, 2), 0);
    assert_eq!(accepted.index_of(255, 0, 2), 1012);
    assert_eq!(accepted.index_of(256, 0, 2), 1016);
    let entries = scanned(&mut accepted);
    assert_eq!(entries, trimmed);
    assert_same_reading(&mut accepted, &mut plain, 2, &trimmed);
}

#[test]
fn fit_on_confirmed_block_keeps_empty_cache_before_first_scan() {
    let mut store = confirmed_store();
    assert!(recorded_of(&store.blocks[0]).is_some());
    assert!(!cached(&store), "the cache is empty after confirmation");
    store.set_limit(509);
    assert_eq!(store.fit(0), 0);
    assert!(!cached(&store), "fit leaves the empty cache empty");
    assert_eq!(store.blocks[0].front, 2);
    assert_eq!(store.first(), Some(2));
    assert_eq!(store.lines(), 254);
    assert_eq!(store.arrival(), 508);
    assert_eq!(store.rows_at(2), 1016);
    let entries = scanned(&mut store);
    assert_eq!(entries, expected_lines(2));
    assert_eq!(
        entries.first().map(|(n, t)| (*n, t.as_str())),
        Some((2, "002abcde"))
    );
    store.check().expect("the store invariants hold");
}
