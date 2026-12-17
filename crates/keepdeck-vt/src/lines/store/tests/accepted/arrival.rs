use super::super::row_of;
use super::RESERVE;
use crate::lines::block::tests::assert_recorded_arrival;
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
    assert_eq!(store.rows_at(4), 383);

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
    assert_eq!(store.rows_at(4), 255);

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
    assert_eq!(store.rows_at(4), 255);
}
