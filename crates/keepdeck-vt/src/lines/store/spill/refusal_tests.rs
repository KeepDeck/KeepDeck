use super::super::tests::{line_texts, store_of};
use super::tests::{block_storage, history, pack_emulator, storage_in, store_issued};
use crate::lines::block::tests::{packed_bytes, recorded_of};
use crate::lines::pack::unpack;
use crate::lines::tests::pack_all;
use crate::lines::{numbered_emulator, LineStore, Packed};
use crate::record::{prepare_spill, prepare_within, Error, MAX_RAW_LEN};
use crate::{Finished, Refusal, Reserve, SpillJob};

fn packed_store(count: u64) -> LineStore {
    let mut store = store_of(count);
    pack_all(&mut store);
    store
}

fn real_refusal(job: &SpillJob) -> Refusal {
    let raw_len = u32::try_from(unpack(job.bytes()).len()).expect("raw length");
    let refusal = prepare_within(job, raw_len - 1)
        .err()
        .expect("the reduced limit refuses the block");
    assert_eq!(refusal.error(), Error::TooLarge);
    refusal
}

#[test]
fn permanent_refusal_skips_the_block_and_keeps_cancel_repeatable() {
    let mut store = packed_store(512);
    let reference = packed_store(512);
    let before = block_storage(&store.blocks[0]);
    let reserve = Reserve {
        session: 130,
        generation: 131,
        id: 132,
    };
    let first = store.take_spill_job(reserve, 0).expect("A is issued");
    assert_eq!(first.base(), 0);
    assert_eq!(store.cancel_spill(first), Finished::Cancelled);
    assert!(store.spill.is_none(), "cancellation frees the cell");
    let job = store
        .take_spill_job(reserve, 0)
        .expect("A is issued again after cancellation");
    assert_eq!(job.base(), 0);
    assert_eq!(job.identity.made, before.made);

    let refusal = real_refusal(&job);
    assert_eq!(refusal.error(), Error::TooLarge);
    assert_eq!(store.refuse_spill(refusal), Finished::Refused);
    assert!(store.spill.is_none(), "the matching refusal frees the cell");
    assert_eq!(storage_in(store.blocks.iter(), before.made), before);
    assert_eq!(line_texts(&store, 4), line_texts(&reference, 4));
    store.check().expect("the refused store is valid");

    let (job_b, receipt_b) = store_issued(
        &mut store,
        Reserve {
            session: 133,
            generation: 134,
            id: 135,
        },
        0,
    );
    assert_eq!(job_b.base(), 256);
    assert_eq!(store.finish_spill(receipt_b), Finished::Accepted);
    assert!(store
        .take_spill_job(
            Reserve {
                session: 136,
                generation: 137,
                id: 138,
            },
            0,
        )
        .is_none());
    assert_eq!(line_texts(&store, 4), line_texts(&reference, 4));
    store.check().expect("the accepted store is valid");
}

#[test]
fn foreign_refusal_is_stale_and_keeps_the_own_attempt_and_block() {
    let mut foreign = packed_store(256);
    let mut own = packed_store(256);
    let foreign_job = foreign
        .take_spill_job(
            Reserve {
                session: 140,
                generation: 141,
                id: 142,
            },
            0,
        )
        .expect("the foreign job is issued");
    let own_job = own
        .take_spill_job(
            Reserve {
                session: 143,
                generation: 144,
                id: 145,
            },
            0,
        )
        .expect("the own job is issued");
    assert_eq!(foreign_job.identity.made, own_job.identity.made);
    assert_eq!(foreign_job.identity.attempt, own_job.identity.attempt);
    assert_ne!(foreign_job.reserve(), own_job.reserve());
    let before = block_storage(&own.blocks[0]);
    let active = own
        .spill
        .as_ref()
        .expect("the own attempt occupies the cell");
    assert!(active.identity == own_job.identity);
    let refusal = real_refusal(&foreign_job);
    assert_eq!(own.refuse_spill(refusal), Finished::Stale);
    let active = own
        .spill
        .as_ref()
        .expect("the own attempt stays in the cell");
    assert!(active.identity == own_job.identity);
    assert!(!own.blocks[0].refused(), "the block is not marked refused");
    assert_eq!(storage_in(own.blocks.iter(), before.made), before);
    own.check().expect("the own store stays valid");

    let receipt = prepare_spill(&own_job).expect("prepared").confirm();
    assert_eq!(own.finish_spill(receipt), Finished::Accepted);
    own.check().expect("the own attempt still finishes");
    assert_eq!(foreign.cancel_spill(foreign_job), Finished::Cancelled);
    foreign.check().expect("the foreign store stays valid");
}

#[test]
fn refusal_for_the_old_attempt_is_stale_while_the_new_attempt_is_active() {
    let mut store = packed_store(256);
    let reserve = Reserve {
        session: 150,
        generation: 151,
        id: 152,
    };
    let job = store.take_spill_job(reserve, 0).expect("the first job");
    let before = block_storage(&store.blocks[0]);
    let first_identity = job.identity;
    let refusal = real_refusal(&job);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
    assert!(store.spill.is_none());
    let retry = store
        .take_spill_job(reserve, 0)
        .expect("the retry uses the same reserve");
    assert_eq!(retry.identity.made, first_identity.made);
    assert_eq!(retry.identity.made, before.made);
    assert_eq!(retry.identity.reserve, first_identity.reserve);
    assert_eq!(retry.identity.reserve, reserve);
    assert_eq!(retry.reserve(), reserve);
    assert_eq!(
        retry.identity.attempt,
        first_identity
            .attempt
            .checked_add(1)
            .expect("the next attempt fits")
    );
    assert!(retry.identity != first_identity, "only the attempt changed");
    let active = store.spill.as_ref().expect("the retry occupies the cell");
    assert!(active.identity == retry.identity);
    assert_eq!(store.refuse_spill(refusal), Finished::Stale);
    let active = store.spill.as_ref().expect("the retry stays in the cell");
    assert!(active.identity == retry.identity);
    assert!(!store.blocks[0].refused());
    assert_eq!(storage_in(store.blocks.iter(), before.made), before);
    store
        .check()
        .expect("the store stays valid after the stale refusal");
    assert!(store
        .take_spill_job(
            Reserve {
                session: 156,
                generation: 157,
                id: 158,
            },
            0,
        )
        .is_none());

    let receipt = prepare_spill(&retry).expect("prepared retry").confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    assert!(store.spill.is_none());
    store
        .check()
        .expect("the accepted retry leaves a valid store");
}

#[test]
fn repeated_refusal_with_an_empty_cell_is_stale() {
    let mut store = packed_store(256);
    let reserve = Reserve {
        session: 160,
        generation: 161,
        id: 162,
    };
    let retry_reserve = Reserve {
        session: 163,
        generation: 164,
        id: 165,
    };
    let job = store.take_spill_job(reserve, 0).expect("the first job");
    let stale_refusal = real_refusal(&job);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
    assert!(store.spill.is_none());
    let retry = store
        .take_spill_job(retry_reserve, 0)
        .expect("the retry is issued");
    let refusal = real_refusal(&retry);
    assert_eq!(store.refuse_spill(refusal), Finished::Refused);
    assert!(store.spill.is_none());
    assert!(store.blocks[0].refused());
    store.check().expect("the refused store is valid");

    assert_eq!(store.refuse_spill(stale_refusal), Finished::Stale);
    assert!(store.spill.is_none());
    assert!(store.blocks[0].refused());
    store.check().expect("the empty cell stays valid");
}

#[test]
fn refusal_after_an_accepted_finish_is_stale() {
    let mut store = packed_store(256);
    let job = store
        .take_spill_job(
            Reserve {
                session: 170,
                generation: 171,
                id: 172,
            },
            0,
        )
        .expect("the job is issued");
    let receipt = prepare_spill(&job).expect("prepared").confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    let saved = recorded_of(&store.blocks[0]).expect("the block has its record");
    assert!(store.spill.is_none());
    let refusal = real_refusal(&job);
    assert_eq!(store.refuse_spill(refusal), Finished::Stale);
    assert!(store.spill.is_none());
    assert_eq!(recorded_of(&store.blocks[0]), Some(saved));
    assert!(!store.blocks[0].refused());
    store.check().expect("the accepted store remains valid");
}

#[test]
fn public_prepare_spill_refuses_an_oversized_header_and_marks_the_block() {
    let mut store = store_of(256);
    let made = store.blocks[0].made;
    let mut bytes = Vec::with_capacity(8);
    bytes.extend_from_slice(&(MAX_RAW_LEN + 1).to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    let bytes = bytes.into_boxed_slice();
    let bytes_at = bytes.as_ptr();
    store.install(Packed { made, bytes });
    let job = store
        .take_spill_job(
            Reserve {
                session: 190,
                generation: 191,
                id: 192,
            },
            0,
        )
        .expect("the artificially packed block is issued");
    assert_eq!(job.base(), 0);
    assert_eq!(job.bytes().as_ptr(), bytes_at);
    assert_eq!(&job.bytes()[..4], &(MAX_RAW_LEN + 1).to_le_bytes());

    let refusal = prepare_spill(&job)
        .err()
        .expect("the public limit refuses the oversized header");
    assert_eq!(refusal.error(), Error::TooLarge);
    assert_eq!(store.refuse_spill(refusal), Finished::Refused);
    assert!(store.spill.is_none());
    assert!(store.blocks[0].refused());
    assert_eq!(
        packed_bytes(&store.blocks[0])
            .expect("packed bytes")
            .as_ptr(),
        bytes_at
    );
    store.check().expect("the refused store is valid");
}

#[test]
fn vt_emulator_refusal_skips_a_and_issues_b_after_the_same_history() {
    let mut emulator = numbered_emulator(1300);
    pack_emulator(&mut emulator);
    let before = history(&mut emulator);
    let job_a = emulator
        .take_spill_job(
            Reserve {
                session: 200,
                generation: 201,
                id: 202,
            },
            512,
        )
        .expect("A is issued");
    assert_eq!(job_a.base(), 0);
    let refusal = real_refusal(&job_a);
    assert_eq!(emulator.refuse_spill(refusal), Finished::Refused);
    assert_eq!(history(&mut emulator), before);

    let job_b = emulator
        .take_spill_job(
            Reserve {
                session: 203,
                generation: 204,
                id: 205,
            },
            512,
        )
        .expect("B is issued after the refusal");
    assert_eq!(job_b.base(), 256);
    assert_eq!(history(&mut emulator), before);
    assert_eq!(emulator.cancel_spill(job_b), Finished::Cancelled);
    assert_eq!(history(&mut emulator), before);
}
