use std::sync::Arc;

use super::{assert_same_reading, confirm_record, reference_store, RESERVE};
use crate::lines::block::tests::{
    held_lines_len, held_start, index_owners, packed_bytes, packed_owner, recorded_index_ptr,
    recorded_of,
};
use crate::lines::tests::printed;
use crate::lines::{Closed, LineStore};

fn fragment_stores() -> (LineStore, LineStore) {
    let mut plain = reference_store();
    let mut accepted = reference_store();
    confirm_record(&mut accepted);
    assert!(recorded_of(&accepted.blocks[0]).is_some());
    assert!(recorded_of(&plain.blocks[0]).is_none());

    for store in [&mut plain, &mut accepted] {
        store.set_aside(256);
        for number in (10..=20).chain(30..=40) {
            let text = format!("{number:03}abcde");
            let rows = printed(text.as_bytes(), 2, 20);
            assert_eq!(rows.len(), 4, "line {number}");
            store.push(&rows, 256 + number, Some(2));
        }
        assert_eq!(
            store.close_frame(10),
            Closed::Matched {
                next: 256,
                changed: Vec::new(),
            }
        );
    }
    (accepted, plain)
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
