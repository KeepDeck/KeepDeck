use super::super::assert_same_rows;
use super::super::row_of;
use super::{assert_same_reading, confirm_record, RESERVE};
use crate::lines::block::tests::{assert_recorded_arrival, recorded_of};
use crate::lines::tests::{pack_all, printed};
use crate::lines::LineStore;
use crate::record::prepare_spill;
use crate::{Finished, Row};

fn long_line(height: usize) -> Vec<Row> {
    let bytes = vec![b'x'; 2 * height];
    let rows = printed(&bytes, 2, 2 * height + 4);
    assert_eq!(rows.len(), height, "the printed line has {height} rows");
    rows
}

fn arrival_store() -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&long_line(256), 0, None);
    for number in 1..=253 {
        store.push(&[row_of(number)], number, None);
    }
    store.push(&long_line(3), 254, None);
    store.push(&long_line(200), 255, None);
    store
}

fn arrival_values() -> Vec<u32> {
    let mut arrivals = vec![1; 256];
    arrivals[0] = 256;
    arrivals[254] = 3;
    arrivals[255] = 200;
    arrivals
}

fn expected_lines() -> Vec<(u64, String)> {
    let mut lines = Vec::with_capacity(256);
    lines.push((0, "x".repeat(512)));
    for number in 1..=253 {
        lines.push((number, format!("{number:04}")));
    }
    lines.push((254, "x".repeat(6)));
    lines.push((255, "x".repeat(400)));
    lines
}

#[test]
fn recorded_arrival_keeps_first_height_when_trimmed_before_confirmation() {
    let height = 256;
    let rows = long_line(height);
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&rows, 0, None);
    for number in 1..=255 {
        store.push(&[row_of(number)], number, None);
    }
    assert_eq!(store.arrival(), 511);
    assert_eq!(store.rows_at(4).expect("the body is available"), 383);

    pack_all(&mut store);
    let job = store
        .take_spill_job(RESERVE, 0)
        .expect("the full packed block is eligible");
    store.set_limit(255);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks[0].front, 1);
    assert_eq!(store.blocks[0].end, 256);
    assert_eq!(store.lines(), 255);
    assert_eq!(store.arrival(), 255);
    assert_eq!(store.rows_at(4).expect("the body is available"), 255);

    let prepared = prepare_spill(&job).expect("prepared after trim");
    let receipt = prepared.confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);

    let block = &store.blocks[0];
    assert_eq!(block.base, 0);
    assert_eq!(block.front, 1);
    assert_eq!(block.end, 256);
    assert_eq!(block.len(), 256);
    assert_eq!(store.first(), Some(1));
    assert_eq!(store.lines(), 255);
    store.check().expect("the recorded trimmed store is valid");
    let mut expected = vec![1; 256];
    expected[0] = 256;
    assert_recorded_arrival(block, &expected);
    assert_eq!(store.arrival(), 255);
    assert_eq!(store.rows_at(4).expect("the body is available"), 255);
}

#[test]
fn recorded_small_stores_all_original_heights_across_pull_and_fit() {
    let mut plain = arrival_store();
    let mut accepted = arrival_store();
    let expected = expected_lines();
    let arrivals = arrival_values();
    confirm_record(&mut accepted);
    assert!(recorded_of(&plain.blocks[0]).is_none());
    assert!(recorded_of(&accepted.blocks[0]).is_some());
    assert_recorded_arrival(&accepted.blocks[0], &arrivals);
    for store in [&plain, &accepted] {
        store.check().expect("the initial store is valid");
        assert_eq!(store.blocks.len(), 1);
        assert_eq!(store.blocks[0].base, 0);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(0));
        assert_eq!(store.lines(), 256);
        assert_eq!(store.arrival(), 712);
        assert_eq!(store.rows_at(4).expect("the body is available"), 483);
    }
    assert_same_reading(&mut accepted, &mut plain, 4, &expected);

    let left = plain.pull().expect("plain pulls line 255");
    let right = accepted.pull().expect("accepted pulls line 255");
    assert_eq!(left.number, 255);
    assert_eq!(right.number, 255);
    assert_eq!(left.arrival, Some(200));
    assert_eq!(right.arrival, Some(200));
    assert_eq!(left.rows.len(), 100);
    assert_eq!(right.rows.len(), 100);
    assert_same_rows(&left.rows, &right.rows, "pulled line 255");
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after pull 255");
        assert_eq!(store.blocks[0].base, 0);
        assert_eq!(store.blocks[0].front, 0);
        assert_eq!(store.blocks[0].end, 255);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(0));
        assert_eq!(store.lines(), 255);
        assert_eq!(store.arrival(), 512);
        assert_eq!(store.rows_at(4).expect("the body is available"), 383);
    }
    assert_recorded_arrival(&accepted.blocks[0], &arrivals);
    assert_same_reading(&mut accepted, &mut plain, 4, &expected[..255]);

    plain.set_limit(256);
    accepted.set_limit(256);
    assert_eq!(plain.fit(0), 0);
    assert_eq!(accepted.fit(0), 0);
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after fit");
        assert_eq!(store.blocks[0].base, 0);
        assert_eq!(store.blocks[0].front, 1);
        assert_eq!(store.blocks[0].end, 255);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(1));
        assert_eq!(store.lines(), 254);
        assert_eq!(store.arrival(), 256);
        assert_eq!(store.rows_at(4).expect("the body is available"), 255);
    }
    assert_recorded_arrival(&accepted.blocks[0], &arrivals);
    assert_same_reading(&mut accepted, &mut plain, 4, &expected[1..255]);

    let left = plain.pull().expect("plain pulls line 254");
    let right = accepted.pull().expect("accepted pulls line 254");
    assert_eq!(left.number, 254);
    assert_eq!(right.number, 254);
    assert_eq!(left.arrival, Some(3));
    assert_eq!(right.arrival, Some(3));
    assert_eq!(left.rows.len(), 2);
    assert_eq!(right.rows.len(), 2);
    assert_same_rows(&left.rows, &right.rows, "pulled line 254");
    for store in [&plain, &accepted] {
        store.check().expect("the store is valid after pull 254");
        assert_eq!(store.blocks[0].base, 0);
        assert_eq!(store.blocks[0].front, 1);
        assert_eq!(store.blocks[0].end, 254);
        assert_eq!(store.blocks[0].len(), 256);
        assert_eq!(store.first(), Some(1));
        assert_eq!(store.lines(), 253);
        assert_eq!(store.arrival(), 253);
        assert_eq!(store.rows_at(4).expect("the body is available"), 253);
    }
    assert_recorded_arrival(&accepted.blocks[0], &arrivals);
    assert_same_reading(&mut accepted, &mut plain, 4, &expected[1..254]);
}
