use super::super::super::tests::line_texts;
use super::{changed_reprint, packed_store, real_refusal};
use crate::lines::tests::pack_all;
use crate::lines::LineStore;
use crate::{Finished, Reserve};

fn assert_made_absent(store: &LineStore, made: u64) {
    assert!(
        !store.blocks.iter().any(|block| block.made == made),
        "the old block is no longer held"
    );
    assert!(
        !store
            .pending
            .iter()
            .flat_map(|pending| pending.blocks.iter())
            .any(|block| block.made == made),
        "the old block is not pending"
    );
}

#[test]
fn late_refusal_after_full_eviction_is_stale_and_the_next_block_is_issued() {
    let mut store = packed_store(512);
    let mut reference = packed_store(512);
    let job = store
        .take_spill_job(
            Reserve {
                session: 280,
                generation: 281,
                id: 282,
            },
            0,
        )
        .expect("A is issued");
    let first_identity = job.identity;
    let old_made = first_identity.made;
    let refusal = real_refusal(&job);

    store.set_limit(256);
    reference.set_limit(256);
    assert_eq!(store.fit(0), 0);
    assert_eq!(reference.fit(0), 0);
    assert_made_absent(&store, old_made);
    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.blocks[0].base, 256);
    let next_made = store.blocks[0].made;
    assert_ne!(next_made, old_made);
    let active = store
        .spill
        .as_ref()
        .expect("the old attempt still occupies the cell");
    assert!(active.identity == first_identity);
    assert_eq!(line_texts(&store, 4), line_texts(&reference, 4));
    store
        .check()
        .expect("the removed block is allowed until its response");

    assert_eq!(store.refuse_spill(refusal), Finished::Stale);
    assert!(store.spill.is_none(), "the stale refusal frees the cell");
    assert_made_absent(&store, old_made);
    assert!(!store.blocks[0].refused());
    assert_eq!(line_texts(&store, 4), line_texts(&reference, 4));
    store
        .check()
        .expect("the store is valid after the stale refusal");

    let next = store
        .take_spill_job(
            Reserve {
                session: 283,
                generation: 284,
                id: 285,
            },
            0,
        )
        .expect("B is issued after the stale refusal");
    assert_eq!(next.base(), 256);
    assert_eq!(next.identity.made, next_made);
    assert_eq!(store.cancel_spill(next), Finished::Cancelled);
    assert!(store.spill.is_none());
    store.check().expect("B leaves a valid store");
}

#[test]
fn late_refusal_after_a_changed_reprint_is_stale_and_the_replacement_is_issued() {
    let mut store = packed_store(256);
    let mut reference = packed_store(256);
    let job = store
        .take_spill_job(
            Reserve {
                session: 290,
                generation: 291,
                id: 292,
            },
            0,
        )
        .expect("A is issued");
    let first_identity = job.identity;
    let old_made = first_identity.made;
    let refusal = real_refusal(&job);

    store.set_aside(256);
    reference.set_aside(256);
    changed_reprint(&mut store);
    changed_reprint(&mut reference);
    assert_made_absent(&store, old_made);
    assert!(!store.has_pending());
    assert_eq!(store.blocks.len(), 1);
    let new_made = store.blocks[0].made;
    assert_ne!(new_made, old_made);
    assert!(!store.blocks[0].refused());
    let active = store
        .spill
        .as_ref()
        .expect("the old attempt still occupies the cell");
    assert!(active.identity == first_identity);
    assert_eq!(line_texts(&store, 4), line_texts(&reference, 4));
    assert!(line_texts(&store, 4)
        .iter()
        .any(|(number, text)| *number == 15 && text == "0999"));
    store
        .check()
        .expect("the replaced block is allowed until its response");

    assert_eq!(store.refuse_spill(refusal), Finished::Stale);
    assert!(store.spill.is_none(), "the stale refusal frees the cell");
    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.blocks[0].made, new_made);
    assert!(!store.blocks[0].refused());
    assert_made_absent(&store, old_made);
    assert_eq!(line_texts(&store, 4), line_texts(&reference, 4));
    store
        .check()
        .expect("the store is valid after the stale refusal");

    pack_all(&mut store);
    let next = store
        .take_spill_job(
            Reserve {
                session: 293,
                generation: 294,
                id: 295,
            },
            0,
        )
        .expect("the replacement is issued after packing");
    assert_eq!(next.base(), 0);
    assert_eq!(next.identity.made, new_made);
    assert_eq!(store.cancel_spill(next), Finished::Cancelled);
    assert!(store.spill.is_none());
    store.check().expect("the replacement leaves a valid store");
}
