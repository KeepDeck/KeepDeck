use super::accepted::confirm_record;
use super::{cached, scanned};
use crate::lines::block::tests::{closed_bytes, packed_bytes, plain_headers, recorded_of};
use crate::lines::pack::{Source, Unpacked};
use crate::lines::tests::{pack_all, printed};
use crate::lines::{pack, LineStore};
use crate::record::prepare_spill;
use crate::{Finished, Reserve};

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

const SPILL: Reserve = Reserve {
    session: 41,
    generation: 42,
    id: 43,
};

fn two_line_store() -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&printed(b"ab", 4, 20), 0, Some(1));
    store.push(&printed(b"abcdefghij", 4, 20), 1, Some(5));
    store.blocks[0].close();
    store
}

#[test]
fn pending_pack_job_on_live_remainder_keeps_head_and_neighbor_lines() {
    let mut store = two_line_store();
    let old_made = store.blocks[0].made;
    let job = store.take_pack_job().expect("the closed source is offered");
    let tail = store.split_last(1).expect("a valid item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    assert_eq!(store.blocks.len(), 2);
    assert_eq!(store.blocks[0].made, old_made);
    assert_eq!((store.blocks[0].front, store.blocks[0].end), (0, 1));
    assert!(closed_bytes(&store.blocks[0]).is_some());
    assert_eq!(store.blocks[1].made, old_made + 1);
    assert_eq!(store.blocks[1].base, 1);
    assert_eq!(store.blocks[1].number(0), 1);
    assert_eq!((store.blocks[1].front, store.blocks[1].end), (0, 1));
    assert_eq!(store.blocks[1].shape(0).cells(), 8);
    assert_eq!(store.blocks[1].rows(0), 2);
    assert_eq!(store.blocks[1].arrival(0), 2);
    assert!(closed_bytes(&store.blocks[1]).is_none());
    assert!(packed_bytes(&store.blocks[1]).is_none());
    assert_eq!(store.rows_at(4), 3);
    assert_eq!(store.arrival(), 3);
    assert_eq!(store.lines(), 2);
    assert_eq!(store.high(), 2);
    store.check().expect("the split store is valid");

    store.install(pack(&job));
    assert_eq!(store.blocks.len(), 2);
    assert_eq!(store.blocks[0].made, old_made);
    assert_eq!((store.blocks[0].front, store.blocks[0].end), (0, 1));
    assert_eq!(
        (store.blocks[0].rows(0), store.blocks[0].arrival(0)),
        (1, 1)
    );
    assert!(packed_bytes(&store.blocks[0]).is_some());
    assert_eq!(store.blocks[1].made, old_made + 1);
    assert_eq!(store.blocks[1].base, 1);
    assert_eq!(store.blocks[1].number(0), 1);
    assert_eq!((store.blocks[1].front, store.blocks[1].end), (0, 1));
    assert_eq!(store.blocks[1].shape(0).cells(), 8);
    assert_eq!(
        (store.blocks[1].rows(0), store.blocks[1].arrival(0)),
        (2, 2)
    );
    assert!(closed_bytes(&store.blocks[1]).is_none());
    assert!(packed_bytes(&store.blocks[1]).is_none());
    assert!(!cached(&store), "installation leaves the cache empty");
    assert_eq!(
        scanned(&mut store),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())]
    );
    assert_eq!(store.rows_at(4), 3);
    assert_eq!(store.arrival(), 3);
    store.check().expect("the packed split store is valid");
}

#[test]
fn pending_spill_job_on_live_remainder_is_accepted_without_expanding_the_source() {
    let mut store = two_line_store();
    pack_all(&mut store);
    let old_made = store.blocks[0].made;
    let job = store
        .take_spill_job(SPILL, 0)
        .expect("the packed source is offered");
    let receipt = prepare_spill(&job).expect("prepared spill").confirm();
    let tail = store.split_last(1).expect("a valid item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    assert_eq!(store.blocks.len(), 2);
    assert_eq!(store.blocks[0].made, old_made);
    assert_eq!((store.blocks[0].front, store.blocks[0].end), (0, 1));
    assert!(
        cached(&store),
        "the split read the live source through the cache"
    );
    assert_eq!(store.blocks[1].made, old_made + 1);
    assert_eq!(store.blocks[1].base, 1);
    assert_eq!(store.blocks[1].number(0), 1);
    assert_eq!((store.blocks[1].front, store.blocks[1].end), (0, 1));
    assert_eq!(store.blocks[1].shape(0).cells(), 8);
    assert_eq!(store.blocks[1].rows(0), 2);
    assert_eq!(store.blocks[1].arrival(0), 2);
    assert!(packed_bytes(&store.blocks[1]).is_none());
    assert_eq!(store.rows_at(4), 3);
    assert_eq!(store.arrival(), 3);
    store.check().expect("the split store is valid");

    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    assert!(recorded_of(&store.blocks[0]).is_some());
    assert_eq!(store.blocks[0].made, old_made);
    assert_eq!((store.blocks[0].front, store.blocks[0].end), (0, 1));
    assert_eq!(
        (store.blocks[0].rows(0), store.blocks[0].arrival(0)),
        (1, 1)
    );
    assert!(
        cached(&store),
        "recording kept the live source in the cache"
    );
    assert_eq!(store.blocks[1].made, old_made + 1);
    assert_eq!(store.blocks[1].base, 1);
    assert_eq!(store.blocks[1].number(0), 1);
    assert_eq!((store.blocks[1].front, store.blocks[1].end), (0, 1));
    assert_eq!(store.blocks[1].shape(0).cells(), 8);
    assert_eq!(
        (store.blocks[1].rows(0), store.blocks[1].arrival(0)),
        (2, 2)
    );
    assert!(closed_bytes(&store.blocks[1]).is_none());
    assert!(packed_bytes(&store.blocks[1]).is_none());
    assert_eq!(
        scanned(&mut store),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())]
    );
    assert_eq!(store.rows_at(4), 3);
    assert_eq!(store.arrival(), 3);
    assert_eq!(store.lines(), 2);
    assert_eq!(store.high(), 2);
    store.check().expect("the recorded split store is valid");
}

#[test]
fn pack_job_after_last_held_source_line_leaves_the_new_head_unchanged() {
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&printed(b"abcdefghij", 4, 20), 0, Some(5));
    store.blocks[0].close();
    let old_made = store.blocks[0].made;
    let job = store.take_pack_job().expect("the closed source is offered");
    let packed = pack(&job);
    let tail = store.split_last(1).expect("a valid item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (1, 1, None));
    assert_eq!(store.blocks.len(), 1);
    let head = &store.blocks[0];
    assert_ne!(head.made, old_made);
    assert_eq!(head.base, 0);
    assert_eq!(head.number(0), 0);
    assert_eq!((head.front, head.end), (0, 1));
    assert_eq!(head.shape(0).cells(), 8);
    assert_eq!(head.rows(0), 2);
    assert_eq!(head.arrival(0), 2);
    assert!(plain_headers(head).is_some());
    assert!(closed_bytes(head).is_none());
    assert!(packed_bytes(head).is_none());
    assert_eq!(store.first(), Some(0));
    assert_eq!(store.lines(), 1);
    assert_eq!(store.high(), 1);
    assert!(!store.holds(1));
    assert_eq!(store.rows_at(4), 2);
    assert_eq!(store.arrival(), 2);
    assert!(matches!(
        store
            .cache
            .peek(old_made, Source::Packed(packed.bytes.as_ref())),
        Unpacked::Owned(_)
    ));
    store.check().expect("the split store is valid");

    let made = head.made;
    store.install(packed);
    assert_eq!(store.blocks.len(), 1);
    let head = &store.blocks[0];
    assert_eq!(head.made, made);
    assert_eq!(head.base, 0);
    assert_eq!(head.number(0), 0);
    assert_eq!((head.front, head.end), (0, 1));
    assert_eq!(head.shape(0).cells(), 8);
    assert_eq!((head.rows(0), head.arrival(0)), (2, 2));
    assert!(plain_headers(head).is_some());
    assert!(closed_bytes(head).is_none());
    assert!(packed_bytes(head).is_none());
    assert_eq!(store.first(), Some(0));
    assert_eq!(store.lines(), 1);
    assert_eq!(store.high(), 1);
    assert_eq!(store.rows_at(4), 2);
    assert_eq!(store.arrival(), 2);
    assert_eq!(scanned(&mut store), [(0, "abcdefgh".to_string())]);
    store.check().expect("the unchanged split store is valid");
}

#[test]
fn late_spill_after_last_held_source_line_is_stale_and_leaves_the_new_head() {
    for front in [0, 1] {
        let tall = printed(b"abcdefghij", 4, 20);
        let mut store = LineStore::new(usize::MAX, 4);
        if front == 0 {
            store.push(&tall, 0, Some(5));
        } else {
            store.push(&printed(b"ab", 4, 20), 0, Some(1));
            store.push(&tall, 1, Some(5));
        }
        store.blocks[0].close();
        pack_all(&mut store);
        if front > 0 {
            store.set_limit(5);
            assert_eq!(store.fit(0), 0);
            assert_eq!((store.blocks[0].front, store.blocks[0].end), (1, 2));
        }
        let old_made = store.blocks[0].made;
        let job = store
            .take_spill_job(SPILL, 0)
            .expect("the packed source is offered");
        let receipt = prepare_spill(&job).expect("prepared spill").confirm();
        let tail = store.split_last(1).expect("a valid item boundary");
        assert_eq!(
            (tail.number, tail.rows.len(), tail.arrival),
            (front as u64 + 1, 1, None)
        );
        assert_eq!(store.blocks.len(), 1);
        let head = &store.blocks[0];
        assert_ne!(head.made, old_made);
        assert_eq!(head.base, front as u64);
        assert_eq!(head.number(0), front as u64);
        assert_eq!((head.front, head.end), (0, 1));
        assert_eq!(head.shape(0).cells(), 8);
        assert_eq!(head.rows(0), 2);
        assert_eq!(head.arrival(0), 2);
        assert!(plain_headers(head).is_some());
        assert!(closed_bytes(head).is_none());
        assert!(packed_bytes(head).is_none());
        assert_eq!(store.first(), Some(front as u64));
        assert_eq!(store.lines(), 1);
        assert_eq!(store.high(), front as u64 + 1);
        assert!(!store.holds(front as u64 + 1));
        assert_eq!(store.rows_at(4), 2);
        assert_eq!(store.arrival(), 2);
        assert!(matches!(
            store.cache.peek(old_made, Source::Packed(job.bytes())),
            Unpacked::Owned(_)
        ));
        store.check().expect("the split store is valid");

        let made = head.made;
        assert_eq!(store.finish_spill(receipt), Finished::Stale);
        assert!(store.spill.is_none());
        let head = &store.blocks[0];
        assert_eq!(head.made, made);
        assert_eq!(head.base, front as u64);
        assert_eq!(head.number(0), front as u64);
        assert_eq!((head.front, head.end), (0, 1));
        assert_eq!(head.shape(0).cells(), 8);
        assert_eq!((head.rows(0), head.arrival(0)), (2, 2));
        assert!(plain_headers(head).is_some());
        assert!(closed_bytes(head).is_none());
        assert!(packed_bytes(head).is_none());
        assert_eq!(store.first(), Some(front as u64));
        assert_eq!(store.lines(), 1);
        assert_eq!(store.high(), front as u64 + 1);
        assert_eq!(store.rows_at(4), 2);
        assert_eq!(store.arrival(), 2);
        assert!(matches!(
            store.cache.peek(old_made, Source::Packed(job.bytes())),
            Unpacked::Owned(_)
        ));
        assert_eq!(
            scanned(&mut store),
            [(front as u64, "abcdefgh".to_string())]
        );
        store.check().expect("the stale split store is valid");
    }
}
