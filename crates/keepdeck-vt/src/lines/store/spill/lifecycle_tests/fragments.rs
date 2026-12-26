use std::sync::Arc;

use super::{assert_cache_forgotten, assert_old_block_gone, filled_cache};
use crate::lines::block::tests::{index_owners, packed_owner};
use crate::lines::pack::{Source, Unpacked};
use crate::lines::store::tests::{
    assert_same_rows, close_reprint, fragment_stores, line_texts, reference_line, scanned,
};
use crate::lines::tests::printed;
use crate::lines::Closed;
use crate::Reserve;

fn expected_lines(numbers: impl Iterator<Item = u64>) -> Vec<(u64, String)> {
    numbers
        .map(|number| (number, format!("{number:03}abcde")))
        .collect()
}

#[test]
fn fit_removes_first_fragment_and_keeps_cache_until_the_last() {
    let (mut store, _) = fragment_stores();
    let (made, bytes) = filled_cache(&mut store);
    store.set_limit(22);
    assert_eq!(store.fit(0), 0);

    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.first(), Some(30));
    assert_eq!(store.lines(), 11);
    assert_eq!(store.arrival(), 22);
    let remaining = &store.blocks[0];
    assert_eq!(
        (remaining.base, remaining.front, remaining.end),
        (0, 30, 41)
    );
    assert_eq!(index_owners(remaining), Some(1));
    assert_eq!(
        Arc::strong_count(packed_owner(remaining).expect("the packed owner")),
        1
    );
    assert!(matches!(
        store.cache.peek(made, Source::Packed(&bytes)),
        Unpacked::Bytes(_)
    ));
    assert_eq!(line_texts(&store, 2), expected_lines(30..=40));
    store.check().expect("the store after fit is valid");

    store.set_limit(0);
    assert_eq!(store.fit(0), 0);
    assert!(store.blocks.is_empty());
    assert_old_block_gone(&store, made);
    assert_cache_forgotten(&store, made, &bytes);
    store.check().expect("the emptied store is valid");
}

#[test]
fn pulling_last_fragment_keeps_first_cache_and_text() {
    let (mut store, _) = fragment_stores();
    let (made, bytes) = filled_cache(&mut store);
    for number in (30..=40).rev() {
        let pulled = store.pull().expect("a held line is taken back");
        assert_eq!(pulled.number, number);
    }

    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.first(), Some(10));
    assert_eq!(store.lines(), 11);
    assert_eq!(store.arrival(), 22);
    let remaining = &store.blocks[0];
    assert_eq!(
        (remaining.base, remaining.front, remaining.end),
        (0, 10, 21)
    );
    assert_eq!(index_owners(remaining), Some(1));
    assert_eq!(
        Arc::strong_count(packed_owner(remaining).expect("the packed owner")),
        1
    );
    assert!(matches!(
        store.cache.peek(made, Source::Packed(&bytes)),
        Unpacked::Bytes(_)
    ));
    assert_eq!(line_texts(&store, 2), expected_lines(10..=20));

    let expected_rows: Vec<_> = (10..=20)
        .flat_map(|number| {
            let text = format!("{number:03}abcde");
            printed(text.as_bytes(), 2, 20)
        })
        .collect();
    let mut rows = Vec::new();
    let mut starts = Vec::new();
    let mut walk = store.rows_from(0, 2).expect("the body is available");
    while walk
        .next_line(&mut rows, &mut starts)
        .expect("the body is available")
        .is_some()
    {}
    assert_eq!(rows.len(), 44);
    assert_same_rows(&rows, &expected_rows, "the remaining fragment's cells");
    store
        .check()
        .expect("the store after pulling the last fragment is valid");
}

#[test]
fn evict_all_drops_both_fragments_and_their_cache() {
    let (mut store, _) = fragment_stores();
    let (made, bytes) = filled_cache(&mut store);
    store.evict_all();

    assert!(store.blocks.is_empty());
    assert!(!store.has_pending());
    assert_old_block_gone(&store, made);
    assert_cache_forgotten(&store, made, &bytes);
    assert!(store
        .take_spill_job(
            Reserve {
                session: 14,
                generation: 15,
                id: 16,
            },
            0
        )
        .is_none());
    store.check().expect("the emptied store is valid");
}

#[test]
fn repeated_ed3_removes_one_fragment_then_the_other() {
    let (mut store, _) = fragment_stores();
    let (made, bytes) = filled_cache(&mut store);
    let numbers: Vec<u64> = (30..=40).collect();
    let mut reprint = |number| (reference_line(number), 2);
    close_reprint(&mut store, &numbers, &mut reprint);

    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.first(), Some(30));
    assert_eq!(store.lines(), 11);
    assert_eq!(store.arrival(), 22);
    let remaining = &store.blocks[0];
    assert_eq!(
        (remaining.base, remaining.front, remaining.end),
        (0, 30, 41)
    );
    assert_eq!(index_owners(remaining), Some(1));
    assert_eq!(
        Arc::strong_count(packed_owner(remaining).expect("the packed owner")),
        1
    );
    assert!(matches!(
        store.cache.peek(made, Source::Packed(&bytes)),
        Unpacked::Bytes(_)
    ));
    let expected = expected_lines(30..=40);
    assert_eq!(scanned(&mut store), expected);
    assert_eq!(line_texts(&store, 2), expected);
    store
        .check()
        .expect("the store after the repeated ED3 is valid");

    store.set_limit(0);
    assert_eq!(store.fit(0), 0);
    assert!(store.blocks.is_empty());
    assert_old_block_gone(&store, made);
    assert_cache_forgotten(&store, made, &bytes);
    store.check().expect("the emptied store is valid");
}

#[test]
fn unmatched_close_frame_drops_both_fragments_and_cache() {
    let (mut store, _) = fragment_stores();
    let (made, bytes) = filled_cache(&mut store);
    store.set_aside(41);
    assert!(store.blocks.is_empty());
    assert!(store.has_pending());
    assert_eq!(store.close_frame(10), Closed::Unmatched);

    assert!(store.blocks.is_empty());
    assert!(!store.has_pending());
    assert_old_block_gone(&store, made);
    assert_cache_forgotten(&store, made, &bytes);
    store.check().expect("the emptied store is valid");
}
