use super::super::super::tests::{assert_same_rows, assert_same_rows_from, row_of, scanned};
use super::super::tests::{block_storage, storage_in};
use super::{packed_store, real_refusal};
use crate::lines::tests::pack_all;
use crate::lines::LineStore;
use crate::{Finished, Reserve};

fn fill_and_issue(store: &mut LineStore, base: u64) -> u64 {
    for number in base..base + 256 {
        store.push(&[row_of(number)], number, None);
    }
    let made = store.blocks.back().expect("the new block").made;
    pack_all(store);
    let job = store
        .take_spill_job(
            Reserve {
                session: 240,
                generation: 241,
                id: 242,
            },
            0,
        )
        .expect("the new block is issued");
    assert_eq!(job.base(), base);
    assert_eq!(job.identity.made, made);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
    assert!(store.spill.is_none());
    store
        .check()
        .expect("the store with the new block is valid");
    made
}

fn refused_block(store: &mut LineStore) -> (u64, u64) {
    let job = store
        .take_spill_job(
            Reserve {
                session: 250,
                generation: 251,
                id: 252,
            },
            0,
        )
        .expect("A is issued");
    let made = job.identity.made;
    let refusal = real_refusal(&job);
    assert_eq!(store.refuse_spill(refusal), Finished::Refused);
    assert!(store.spill.is_none(), "the refusal frees the cell");
    assert!(store.blocks[0].refused());
    store.check().expect("the refused store is valid");
    (made, job.base())
}

#[test]
fn refused_block_survives_front_trim_and_partial_pull() {
    let mut store = packed_store(256);
    let mut reference = packed_store(256);
    let (made, _) = refused_block(&mut store);
    let before = block_storage(&store.blocks[0]);

    store.set_limit(250);
    reference.set_limit(250);
    assert_eq!(store.fit(0), 0);
    assert_eq!(reference.fit(0), 0);
    assert_eq!(store.blocks[0].front, 6);
    assert_eq!(store.blocks[0].end, 256);
    assert_eq!(store.blocks[0].len(), 256);
    assert_eq!(store.blocks[0].made, made);
    assert!(store.blocks[0].refused());
    assert_eq!(store.lines(), 250);
    assert_eq!(storage_in(store.blocks.iter(), before.made), before);
    assert!(store
        .take_spill_job(
            Reserve {
                session: 253,
                generation: 254,
                id: 255,
            },
            0,
        )
        .is_none());
    assert!(store.spill.is_none());
    assert_eq!(scanned(&mut store), scanned(&mut reference));
    assert_same_rows_from(&store, &reference, 4);
    assert_same_rows_from(&store, &reference, 2);

    let left = store.pull().expect("a partial pull");
    let right = reference.pull().expect("the twin pull");
    assert_eq!(left.number, right.number);
    assert_eq!(left.number, 255);
    assert_eq!(left.arrival, right.arrival);
    assert_same_rows(&left.rows, &right.rows, "pulled rows");
    assert_eq!(store.blocks[0].front, 6);
    assert_eq!(store.blocks[0].end, 255);
    assert_eq!(store.blocks[0].len(), 256);
    assert!(store.blocks[0].refused());
    assert_eq!(store.lines(), 249);
    assert_eq!(storage_in(store.blocks.iter(), before.made), before);
    assert!(store
        .take_spill_job(
            Reserve {
                session: 256,
                generation: 257,
                id: 258,
            },
            0,
        )
        .is_none());
    assert!(store.spill.is_none());
    assert_eq!(scanned(&mut store), scanned(&mut reference));
    assert_same_rows_from(&store, &reference, 4);
    assert_same_rows_from(&store, &reference, 2);
    store.check().expect("the trimmed store is valid");
    reference.check().expect("the twin store is valid");
}

#[test]
fn pulling_a_refused_block_to_empty_allows_a_new_candidate() {
    let mut store = packed_store(256);
    let (old_made, base) = refused_block(&mut store);
    assert_eq!(base, 0);
    for number in (0..256).rev() {
        let pulled = store.pull().expect("a held line is taken back");
        assert_eq!(pulled.number, number);
    }
    assert!(store.blocks.is_empty());
    assert_eq!(store.lines(), 0);
    assert!(store.spill.is_none());
    store.check().expect("the emptied store is valid");
    assert!(store
        .take_spill_job(
            Reserve {
                session: 260,
                generation: 261,
                id: 262,
            },
            0,
        )
        .is_none());

    let new_made = fill_and_issue(&mut store, 256);
    assert_ne!(new_made, old_made);
}

#[test]
fn evict_all_drops_a_refused_block_and_allows_a_new_candidate() {
    let mut store = packed_store(256);
    let (old_made, _) = refused_block(&mut store);
    store.evict_all();
    assert!(store.blocks.is_empty());
    assert_eq!(store.lines(), 0);
    assert!(store.spill.is_none());
    store.check().expect("the emptied store is valid");
    assert!(store
        .take_spill_job(
            Reserve {
                session: 270,
                generation: 271,
                id: 272,
            },
            0,
        )
        .is_none());

    let new_made = fill_and_issue(&mut store, 256);
    assert_ne!(new_made, old_made);
}
