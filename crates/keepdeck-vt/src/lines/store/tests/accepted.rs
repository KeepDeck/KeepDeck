use std::sync::Arc;

use super::{
    assert_same_rows, assert_same_rows_from, cached, line_texts, row_of, scanned, store_of,
};
use crate::lines::block::tests::{
    assert_recorded_arrival, corrupt, packed_bytes, packed_owner, plain_headers, recorded_of,
    Corruption,
};
use crate::lines::tests::{pack_all, printed};
use crate::lines::LineStore;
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

fn narrow_store() -> LineStore {
    let mut store = LineStore::new(usize::MAX, 2);
    let word = printed(b"abcdefgh", 2, 20);
    assert_eq!(word.len(), 4, "line 0");
    store.push(&word, 0, Some(4));
    let tail = printed(b"x", 2, 20);
    assert_eq!(tail.len(), 1, "line 10");
    store.push(&tail, 10, Some(1));
    store
}

fn control_store() -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    let rows = |text: &str| printed(text.as_bytes(), 4, 20);
    store.push(&rows("Z"), 0, Some(2));
    store.push(&rows("ONE"), 1, Some(2));
    store.push(&rows("abcdefgh"), 2, Some(2));
    let x = rows("x");
    for number in 3..=253 {
        store.push(&x, number, Some(2));
    }
    store.push(&rows("ijklmn"), 254, Some(2));
    store.push(&rows("LAST"), 255, Some(2));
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

fn recorded_store() -> LineStore {
    let mut store = store_of(512);
    confirm_record(&mut store);
    store
}

fn accepted_mixed_store() -> (LineStore, Vec<u32>) {
    let arrivals: Vec<u32> = (0..256)
        .map(|index| match index % 4 {
            0 => 1,
            1 => 2,
            2 => 1,
            _ => 3,
        })
        .collect();
    let mut store = LineStore::new(usize::MAX, 4);
    for (index, &arrival) in arrivals.iter().enumerate() {
        store.push(&[row_of(index as u64)], index as u64, Some(arrival));
    }
    confirm_record(&mut store);
    (store, arrivals)
}

fn expected_lines(start: u64) -> Vec<(u64, String)> {
    (start..=255)
        .map(|number| (number, format!("{number:03}abcde")))
        .collect()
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

#[test]
fn confirmed_block_keeps_packed_owner_and_bytes_with_live_job() {
    let mut store = store_of(512);
    pack_all(&mut store);
    let job = store
        .take_spill_job(RESERVE, 0)
        .expect("the oldest block is issued");
    let receipt = prepare_spill(&job).expect("prepared spill").confirm();

    let (bytes_ptr, owner_ptr, strong_count) = {
        let block = &store.blocks[0];
        assert!(recorded_of(block).is_none());
        assert!(!plain_headers(block).expect("plain headers").is_empty());
        let owner = packed_owner(block).expect("packed owner");
        let bytes = packed_bytes(block).expect("packed bytes");
        assert!(!bytes.is_empty());
        (
            bytes.as_ptr(),
            Arc::as_ptr(owner) as usize,
            Arc::strong_count(owner),
        )
    };
    assert_eq!(
        strong_count, 2,
        "the block and live job share the packed owner"
    );

    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    let block = &store.blocks[0];
    assert!(plain_headers(block).is_none());
    assert!(recorded_of(block).is_some());
    assert_eq!(
        packed_bytes(block).expect("packed bytes").as_ptr(),
        bytes_ptr
    );
    let owner = packed_owner(block).expect("packed owner");
    assert_eq!(Arc::as_ptr(owner) as usize, owner_ptr);
    assert_eq!(Arc::strong_count(owner), strong_count);
    assert!(store.spill.is_none());
    store.check().expect("the store invariants hold");
    drop(job);
}

#[test]
fn recorded_arrival_stores_ones_and_each_by_original_index() {
    let store = recorded_store();
    assert_recorded_arrival(&store.blocks[0], &[1; 256]);
    store.check().expect("the store invariants hold");

    let (mut store, arrivals) = accepted_mixed_store();
    assert!(arrivals.contains(&1), "the arrivals include ones");
    assert!(
        arrivals.iter().any(|&value| value != 1),
        "the arrivals include other values"
    );
    assert_recorded_arrival(&store.blocks[0], &arrivals);
    store.check().expect("the store invariants hold");

    let full_arrival = store.arrival();
    let trimmed_arrival = u64::from(arrivals[0]) + u64::from(arrivals[1]);
    let remaining = full_arrival - trimmed_arrival;
    let limit = usize::try_from(remaining).expect("the remaining arrival fits");
    store.set_limit(limit);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks[0].front, 2);
    assert_eq!(store.blocks[0].end, 256);
    assert_eq!(store.blocks[0].len(), 256);
    assert_eq!(store.lines(), 254);
    assert_eq!(store.arrival(), remaining);
    assert_recorded_arrival(&store.blocks[0], &arrivals);
    store.check().expect("the store invariants hold");
}

#[test]
fn recorded_check_rejects_corrupted_lengths_and_bounds() {
    let cases = [
        (
            Corruption::ShortenHashes,
            "block 0 has 255 hashes of 256 lines",
        ),
        (
            Corruption::ShortenHeldLines,
            "block 0 holds 255 lines of 256",
        ),
        (
            Corruption::EnlargeDescriptorLines,
            "block 0 has 256 hashes of 257 lines",
        ),
        (Corruption::ExtendEnd, "block 0 holds 0..257 of 256"),
    ];
    for (corruption, expected) in cases {
        let mut store = recorded_store();
        let block = &mut store.blocks[0];
        block.check(0, true).expect("the fresh record is valid");
        corrupt(block, corruption);
        let error = block
            .check(0, true)
            .expect_err("the corrupted record is rejected without panicking");
        assert_eq!(error, expected);
    }

    let (mut store, _) = accepted_mixed_store();
    let block = &mut store.blocks[0];
    block.check(0, true).expect("the fresh record is valid");
    corrupt(block, Corruption::ShortenArrivals);
    let error = block
        .check(0, true)
        .expect_err("the corrupted record is rejected without panicking");
    assert_eq!(error, "block 0 has 255 arrivals of 256 lines");
}

#[test]
fn confirmed_block_keeps_original_arrival_and_rows_across_width_and_fit() {
    let [mut plain, mut accepted] = [narrow_store(), narrow_store()];
    let expected = vec![(0, "abcdefgh".to_string()), (10, "x".to_string())];

    for store in [&plain, &accepted] {
        store.check().expect("the initial store is valid");
        assert_eq!(store.first(), Some(0));
        assert_eq!(store.lines(), 2);
        assert_eq!(store.arrival(), 5);
        assert_eq!(store.rows_at(2), 5);
        assert_eq!(store.blocks.len(), 2);
        assert_eq!(store.blocks[0].base, 0);
        assert_eq!(store.blocks[0].len(), 1);
        assert_eq!(store.blocks[0].arrival(0), 4);
        assert_eq!(store.blocks[0].rows(0), 4);
        assert_eq!(store.blocks[1].base, 10);
    }

    plain.set_width(4);
    accepted.set_width(4);
    for store in [&plain, &accepted] {
        store.check().expect("the width 4 state is valid");
        assert_eq!(store.blocks[0].arrival(0), 4);
        assert_eq!(store.blocks[0].rows(0), 2);
        assert_eq!(store.rows_at(4), 3);
        assert_eq!(store.arrival(), 5);
    }
    confirm_record(&mut accepted);
    assert!(recorded_of(&plain.blocks[0]).is_none());
    assert!(recorded_of(&accepted.blocks[0]).is_some());

    for (width, rows) in [(4, 3), (2, 5), (4, 3)] {
        plain.set_width(width);
        accepted.set_width(width);
        for store in [&plain, &accepted] {
            store.check().expect("the store invariants hold");
            assert_eq!(store.first(), Some(0));
            assert_eq!(store.lines(), 2);
            assert_eq!(store.arrival(), 5);
            assert_eq!(store.rows_at(width), rows);
            assert_eq!(store.blocks[0].arrival(0), 4);
            assert_eq!(store.blocks[0].rows(0), if width == 2 { 4 } else { 2 });
        }
        assert_same_rows_from(&plain, &accepted, width);
        assert_eq!(scanned(&mut plain), expected);
        assert_eq!(scanned(&mut accepted), expected);
    }

    for store in [&mut plain, &mut accepted] {
        store.set_limit(1);
        assert_eq!(store.fit(0), 0);
        store.check().expect("the trimmed store is valid");
        assert_eq!(store.blocks.len(), 1);
        assert_eq!(store.first(), Some(10));
        assert_eq!(store.lines(), 1);
        assert_eq!(store.arrival(), 1);
        assert_eq!(store.rows_at(4), 1);
        assert_eq!(store.blocks[0].base, 10);
        assert_eq!(store.blocks[0].len(), 1);
        assert!(!store.holds(0));
        assert!(store.holds(10));
        assert_eq!(scanned(store), vec![(10, "x".to_string())]);
    }
    assert_same_rows_from(&plain, &accepted, 4);
}

#[test]
fn confirmed_control_survives_width_change_and_partial_pull() {
    let expected = |start: u64, end: u64| -> Vec<(u64, String)> {
        (start..=end)
            .map(|number| {
                let text = match number {
                    0 => "Z",
                    1 => "ONE",
                    2 => "abcdefgh",
                    3..=253 => "x",
                    254 => "ijklmn",
                    255 => "LAST",
                    _ => unreachable!(),
                };
                (number, text.to_string())
            })
            .collect()
    };
    let mut plain = control_store();
    let mut accepted = control_store();
    assert_eq!(plain.lines(), 256);
    assert_eq!(plain.arrival(), 512);
    assert_eq!(plain.blocks.len(), 1);
    confirm_record(&mut accepted);
    assert!(recorded_of(&plain.blocks[0]).is_none());
    assert!(recorded_of(&accepted.blocks[0]).is_some());
    for store in [&plain, &accepted] {
        store.check().expect("the initial store is valid");
    }
    assert_same_reading(&mut accepted, &mut plain, 4, &expected(0, 255));

    plain.set_limit(509);
    accepted.set_limit(509);
    assert_eq!(plain.fit(0), 0);
    assert_eq!(accepted.fit(0), 0);
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after fit");
        assert_eq!(store.blocks[0].base, 0);
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 256);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 254);
        assert_eq!(store.arrival(), 508);
        assert_eq!(store.rows_at(4), 256);
        assert_eq!(store.rows_at(2), 260);
        assert!(!store.holds(0));
        assert!(!store.holds(1));
        assert!(store.holds(2));
        assert!(store.holds(255));
    }
    assert_same_reading(&mut accepted, &mut plain, 4, &expected(2, 255));

    let left = plain.pull().expect("a line is pulled from the plain store");
    let right = accepted
        .pull()
        .expect("a line is pulled from the accepted store");
    assert_eq!(left.number, 255);
    assert_eq!(right.number, 255);
    assert_eq!(left.arrival, 2);
    assert_eq!(right.arrival, 2);
    assert_eq!(left.rows.len(), 1);
    assert_eq!(right.rows.len(), 1);
    assert_same_rows(&left.rows, &right.rows, "pulled LAST");
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after pull 255");
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 255);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 253);
        assert_eq!(store.arrival(), 506);
        assert_eq!(store.rows_at(4), 255);
        assert_eq!(store.rows_at(2), 258);
        assert!(!store.holds(255));
        assert!(store.holds(254));
    }
    assert_same_reading(&mut accepted, &mut plain, 4, &expected(2, 254));

    plain.set_width(2);
    accepted.set_width(2);
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid at width 2");
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 255);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 253);
        assert_eq!(store.arrival(), 506);
        assert_eq!(store.rows_at(2), 258);
        assert_eq!(store.rows_at(4), 255);
    }
    assert_same_reading(&mut accepted, &mut plain, 2, &expected(2, 254));
    for store in [&plain, &accepted] {
        let block = &store.blocks[0];
        let shape = block.shape(2);
        assert_eq!(shape.cells(), 8);
        assert_eq!(shape.width(), 4);
        assert_eq!(block.rows(2), 4);
        assert_eq!(store.index_of(2, 3, 2), 3);
        assert_eq!(store.index_of(3, 0, 2), 4);
    }
    let mut rows = Vec::new();
    let mut starts = Vec::new();
    let mut walk = accepted.rows_from(0, 2);
    assert_eq!(walk.next_line(&mut rows, &mut starts), Some((2, 0)));
    assert_eq!(starts, [0, 2, 4, 6]);
    assert_eq!(rows.len(), 4);
    assert_eq!(walk.next_line(&mut rows, &mut starts), Some((3, 0)));
    assert_eq!(rows.len(), 5);

    let left = plain.pull().expect("line 254 is pulled from plain");
    let right = accepted.pull().expect("line 254 is pulled from accepted");
    assert_eq!(left.number, 254);
    assert_eq!(right.number, 254);
    assert_eq!(left.arrival, 2);
    assert_eq!(right.arrival, 2);
    assert_eq!(left.rows.len(), 3);
    assert_eq!(right.rows.len(), 3);
    assert_same_rows(&left.rows, &right.rows, "pulled ijklmn");
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after pull 254");
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 254);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 252);
        assert_eq!(store.arrival(), 504);
        assert_eq!(store.rows_at(2), 255);
        assert_eq!(store.rows_at(4), 253);
        assert!(!store.holds(254));
        assert!(store.holds(253));
    }
    assert_same_reading(&mut accepted, &mut plain, 2, &expected(2, 253));

    let left = plain.pull().expect("line 253 is pulled from plain");
    let right = accepted.pull().expect("line 253 is pulled from accepted");
    assert_eq!(left.number, 253);
    assert_eq!(right.number, 253);
    assert_eq!(left.arrival, 2);
    assert_eq!(right.arrival, 2);
    assert_eq!(left.rows.len(), 1);
    assert_eq!(right.rows.len(), 1);
    assert_same_rows(&left.rows, &right.rows, "pulled x");
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after pull 253");
        assert_eq!(store.blocks[0].front, 2);
        assert_eq!(store.blocks[0].end, 253);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(2));
        assert_eq!(store.lines(), 251);
        assert_eq!(store.arrival(), 502);
        assert_eq!(store.rows_at(2), 254);
        assert_eq!(store.rows_at(4), 252);
        assert!(!store.holds(253));
        assert!(store.holds(252));
    }
    assert_same_reading(&mut accepted, &mut plain, 2, &expected(2, 252));
}
