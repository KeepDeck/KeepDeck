use super::accepted::confirm_record;
use crate::lines::tests::{pack_all, printed};
use crate::lines::LineStore;

#[test]
fn split_last_keeps_head_and_returns_tail_in_each_state() {
    for state in 0..3 {
        let rows = printed(b"abcdefghij", 4, 20);
        let mut store = LineStore::new(usize::MAX, 4);
        store.push(&rows, 0, Some(5));
        store.blocks[0].close();
        match state {
            0 => {}
            1 => pack_all(&mut store),
            _ => confirm_record(&mut store),
        }
        assert_eq!(store.blocks[0].rows(0), 3);
        let tail = store.split_last(1).expect("a valid item boundary");
        assert_eq!(tail.number, 1);
        assert_eq!(tail.rows.len(), 1);
        assert!(tail.arrival.is_none());
        assert_eq!(store.blocks.len(), 1);
        assert_eq!(store.blocks[0].made, 1);
        assert_eq!(store.blocks[0].number(0), 0);
        assert_eq!(store.blocks[0].shape(0).cells(), 8);
        assert_eq!(store.blocks[0].rows(0), 2);
        assert_eq!(store.blocks[0].arrival(0), 2);
        assert_eq!(store.rows_at(4), 2);
        assert_eq!(store.arrival(), 2);
        assert_eq!(store.lines(), 1);
        assert_eq!(store.high(), 1);
        store.check().expect("split store invariants");
    }
}

#[test]
fn split_last_keeps_the_remainder_before_the_new_prefix() {
    for state in 0..3 {
        let first = printed(b"ab", 4, 20);
        let long = printed(b"abcdefghij", 4, 20);
        let mut store = LineStore::new(usize::MAX, 4);
        store.push(&first, 0, Some(2));
        store.push(&long, 1, Some(5));
        store.blocks[0].close();
        match state {
            0 => {}
            1 => pack_all(&mut store),
            _ => confirm_record(&mut store),
        }
        let tail = store.split_last(1).expect("a valid item boundary");
        assert_eq!(tail.number, 2);
        assert_eq!(tail.rows.len(), 1);
        assert!(tail.arrival.is_none());
        assert_eq!(store.blocks.len(), 2);
        assert_eq!(store.blocks[0].made, 0);
        assert_eq!((store.blocks[0].front, store.blocks[0].end), (0, 1));
        assert_eq!(store.blocks[1].made, 1);
        assert_eq!(store.blocks[1].number(0), 1);
        assert_eq!(store.blocks[1].shape(0).cells(), 8);
        assert_eq!(store.rows_at(4), 3);
        assert_eq!(store.arrival(), 4);
        assert_eq!(store.lines(), 2);
        assert_eq!(store.high(), 2);
        store.check().expect("split store invariants");
    }
}

#[test]
fn split_last_leaves_open_lines_and_invalid_boundaries_to_pull() {
    let rows = printed(b"abcdefghij", 4, 20);
    let mut open = LineStore::new(usize::MAX, 4);
    open.push(&rows, 0, Some(5));
    assert!(open.split_last(1).is_none());
    assert_eq!(open.blocks[0].len(), 1);
    assert_eq!(open.lines(), 1);
    assert_eq!(open.rows_at(4), 3);
    open.check().expect("open store invariants");

    let rows = printed("a中b".as_bytes(), 6, 20);
    let mut invalid = LineStore::new(usize::MAX, 1);
    invalid.push(&rows, 0, Some(1));
    invalid.blocks[0].close();
    assert_eq!(invalid.blocks[0].rows(0), 4);
    assert!(invalid.split_last(2).is_none());
    assert_eq!(invalid.blocks[0].len(), 1);
    assert_eq!(invalid.blocks[0].rows(0), 4);
    assert_eq!(invalid.lines(), 1);
    assert_eq!(invalid.rows_at(1), 4);
    invalid.check().expect("invalid store invariants");
    let pulled = invalid.pull().expect("the ordinary whole pull");
    assert_eq!(pulled.number, 0);
    assert_eq!(pulled.rows.len(), 4);
    assert_eq!(pulled.arrival, Some(1));
    assert!(invalid.blocks.is_empty());
    invalid.check().expect("pulled store invariants");
}
