use std::sync::Arc;

use super::{ReleaseReady, ReleaseRefusal};
use crate::lines::block::tests::{index_owners, packed_owner};
use crate::lines::pack::unpack_count;
use crate::lines::store::tests::{close_reprint, row_of, SPILL};
use crate::lines::tests::{pack_all, printed};
use crate::lines::{Closed, LineNo, LineStore};
use crate::record::prepare_spill;
use crate::{Cell, Finished, Reserve, Row};

fn simple_row(number: u64, cells: usize) -> Row {
    assert!(cells >= 4, "the number takes four cells");
    let text = format!("{number:04}{}", "x".repeat(cells - 4));
    let cells = text
        .chars()
        .map(|c| Cell::default().holding(std::iter::once(c)))
        .collect();
    Row::of(cells, false)
}

fn cells_for(number: u64) -> usize {
    if number < 16 {
        4 + usize::try_from(number % 2).expect("small remainder")
    } else {
        4 + usize::try_from(number % 4).expect("small remainder")
    }
}

fn store_of_rows(width: usize, mut line: impl FnMut(u64) -> (Vec<Row>, Option<u32>)) -> LineStore {
    let mut store = LineStore::new(usize::MAX, width);
    for number in 0..256 {
        let (rows, arrival) = line(number);
        store.push(&rows, number, arrival);
    }
    pack_all(&mut store);
    let job = store
        .take_spill_job(SPILL, 0)
        .expect("a packed block to spill");
    let prepared = prepare_spill(&job).expect("the spill prepares");
    let receipt = prepared.confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);
    store
}

fn simple_accepted() -> LineStore {
    store_of_rows(8, |number| {
        (
            vec![simple_row(
                number,
                4 + usize::try_from(number % 4).expect("small remainder"),
            )],
            Some(1),
        )
    })
}

fn split_store() -> LineStore {
    let mut store = store_of_rows(8, |number| {
        (vec![simple_row(number, cells_for(number))], Some(1))
    });
    store.set_aside(256);
    for number in 10..=20 {
        let rows = if number == 15 {
            vec![row_of(999)]
        } else {
            vec![simple_row(number, cells_for(number))]
        };
        store.push(&rows, 256 + number, Some(1));
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: 256,
            changed: vec![LineNo(15)],
        }
    );
    assert_eq!(store.blocks.len(), 3, "two fragments and one plain line");
    store
}

#[test]
fn a_whole_simple_record_is_ready_with_its_max_cells() {
    let store = simple_accepted();
    let owners = index_owners(&store.blocks[0]);
    let packed = Arc::strong_count(packed_owner(&store.blocks[0]).expect("packed body"));
    let unpacked = unpack_count();
    assert_eq!(
        store.check_release(SPILL, 0),
        Ok(ReleaseReady {
            made: store.blocks[0].made,
            max_cells: 7,
        })
    );
    assert_eq!(index_owners(&store.blocks[0]), owners);
    assert_eq!(
        Arc::strong_count(packed_owner(&store.blocks[0]).expect("packed body")),
        packed
    );
    assert_eq!(unpack_count(), unpacked);
    assert!(store.read.is_none());
    store.check().expect("the store is valid");
}

#[test]
fn two_fragments_are_checked_together_with_their_max_cells() {
    let store = split_store();
    assert_eq!(store.blocks[0].made, store.blocks[2].made);
    assert_eq!(
        store.check_release(SPILL, 0),
        Ok(ReleaseReady {
            made: store.blocks[0].made,
            max_cells: 7,
        })
    );
}

#[test]
fn a_window_over_one_fragment_refuses_the_whole_record() {
    let mut store = split_store();
    assert_eq!(store.rows_at(8), 11, "five, one plain and five rows");
    store.show(1, 8, 6..7);
    assert_eq!(store.check_release(SPILL, 0), Err(ReleaseRefusal::Window));
}

#[test]
fn keep_counts_held_lines_across_number_gaps() {
    let mut store = store_of_rows(8, |number| {
        (vec![simple_row(number, cells_for(number))], Some(1))
    });
    let numbers: Vec<u64> = (10..=20).chain(30..=40).collect();
    close_reprint(&mut store, &numbers, &mut |number| {
        (vec![simple_row(number, cells_for(number))], 1)
    });
    assert_eq!(store.blocks.len(), 2);
    assert_eq!(store.lines(), 22);
    store.push(&[simple_row(100, 8)], 100, Some(1));
    assert_eq!(store.lines(), 23);
    let expected = Ok(ReleaseReady {
        made: store.blocks[0].made,
        max_cells: 7,
    });
    for keep in [0, 1] {
        assert_eq!(store.check_release(SPILL, keep), expected, "keep {keep}");
    }
    for keep in [2, 12, 23] {
        assert_eq!(
            store.check_release(SPILL, keep),
            Err(ReleaseRefusal::Keep),
            "keep {keep}"
        );
    }
}

#[test]
fn another_generation_does_not_match_the_record() {
    let store = simple_accepted();
    let foreign = Reserve {
        generation: SPILL.generation + 1,
        ..SPILL
    };
    assert_eq!(
        store.check_release(foreign, 0),
        Err(ReleaseRefusal::Missing)
    );
}

#[test]
fn an_active_read_refuses_until_it_is_cancelled() {
    let mut store = simple_accepted();
    let owners = index_owners(&store.blocks[0]);
    let packed = Arc::strong_count(packed_owner(&store.blocks[0]).expect("packed body"));
    let unpacked = unpack_count();
    let job = store
        .take_read_job(SPILL)
        .expect("the record issues a read");
    assert_eq!(
        store.check_release(SPILL, 0),
        Err(ReleaseRefusal::ReadActive)
    );
    assert!(store.read.is_some(), "the check leaves the read cell");
    assert!(store.take_read_job(SPILL).is_none());
    assert_eq!(index_owners(&store.blocks[0]), owners);
    assert_eq!(
        Arc::strong_count(packed_owner(&store.blocks[0]).expect("packed body")),
        packed
    );
    assert_eq!(unpack_count(), unpacked);
    assert!(store.cancel_read(job));
    assert!(store.read.is_none());
    assert_eq!(
        store.check_release(SPILL, 0),
        Ok(ReleaseReady {
            made: store.blocks[0].made,
            max_cells: 7,
        })
    );
    assert_eq!(index_owners(&store.blocks[0]), owners);
}

#[test]
fn complex_lines_refuse_the_record() {
    let arrival = store_of_rows(8, |number| {
        (vec![row_of(number)], Some(if number == 7 { 2 } else { 1 }))
    });
    assert_eq!(
        arrival.check_release(SPILL, 0),
        Err(ReleaseRefusal::Arrival)
    );

    let unit = store_of_rows(8, |number| {
        let rows = if number == 7 {
            printed("中".as_bytes(), 8, 8)
        } else {
            vec![row_of(number)]
        };
        (rows, Some(1))
    });
    assert_eq!(unit.check_release(SPILL, 0), Err(ReleaseRefusal::Unit));

    let rows = store_of_rows(4, |number| {
        let rows = if number == 7 {
            printed(b"abcdefgh", 4, 20)
        } else {
            vec![row_of(number)]
        };
        (rows, Some(1))
    });
    assert_eq!(rows.check_release(SPILL, 0), Err(ReleaseRefusal::Rows));
}
