use super::super::tests::{line_texts, row_of, store_of};
use super::tests::{
    block_storage, history, pack_emulator, storage_in, store_issued, stored_rows, BlockStorage,
};
use crate::lines::block::tests::{packed_bytes, recorded_of};
use crate::lines::pack::unpack;
use crate::lines::tests::pack_all;
use crate::lines::{numbered_emulator, Closed, LineStore};
use crate::record::{check_prepared_spill, prepare_spill, prepare_within, Error};
use crate::{Finished, Receipt, Reserve, SpillJob, VtEmulator};

fn packed_emulator() -> VtEmulator {
    let mut emulator = numbered_emulator(1300);
    pack_emulator(&mut emulator);
    emulator
}

fn issued(emulator: &mut VtEmulator, reserve: Reserve, keep: usize) -> (SpillJob, Receipt) {
    let job = emulator
        .take_spill_job(reserve, keep)
        .expect("an eligible spill job");
    let prepared = prepare_spill(&job).expect("prepared spill");
    let receipt = prepared.confirm();
    (job, receipt)
}

fn issued_store(reserve: Reserve) -> (LineStore, BlockStorage, SpillJob, Receipt) {
    let mut store = store_of(512);
    pack_all(&mut store);
    let before = block_storage(&store.blocks[0]);
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    assert_eq!(job.base(), 0);
    (store, before, job, receipt)
}

fn reject_corrupted_receipt(corrupt: impl FnOnce(&mut Receipt, Reserve)) {
    let reserve = Reserve {
        session: 60,
        generation: 61,
        id: 62,
    };
    let retry_reserve = Reserve {
        session: 63,
        generation: 64,
        id: 65,
    };
    let (mut store, before, job, mut receipt) = issued_store(reserve);
    let identity = job.identity;
    assert_eq!(receipt.descriptor.id, reserve.id);
    assert_eq!(receipt.descriptor.base, 0);
    assert_eq!(receipt.descriptor.lines, 256);
    corrupt(&mut receipt, reserve);
    assert!(
        receipt.identity == identity,
        "the attempt identity is unchanged"
    );
    let active = store.spill.as_ref().expect("the spill cell stays occupied");
    assert!(
        active.identity == identity,
        "finish sees the same occupied attempt"
    );
    assert_eq!(store.finish_spill(receipt), Finished::Stale);
    assert!(store.spill.is_none(), "the rejected spill frees its cell");
    assert_eq!(storage_in(store.blocks.iter(), before.made), before);
    store
        .check()
        .expect("the rejected spill leaves a valid store");

    let retry = store
        .take_spill_job(retry_reserve, 0)
        .expect("the unchanged block is issued again");
    assert_eq!(retry.base(), 0);
    assert_eq!(retry.identity.made, before.made);
    let receipt = prepare_spill(&retry).expect("prepared retry").confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    store.check().expect("the accepted retry is valid");
}

#[test]
fn finish_spill_accepts_and_next_take_skips_the_recorded_block() {
    let mut emulator = packed_emulator();
    let mut unconfirmed = packed_emulator();
    assert!(stored_rows(&emulator) >= 1024, "two full candidates");
    let before = history(&mut emulator);
    assert_eq!(history(&mut unconfirmed), before);
    let reserve = Reserve {
        session: 1,
        generation: 2,
        id: 3,
    };
    let job = emulator
        .take_spill_job(reserve, 512)
        .expect("the oldest candidate");
    assert_eq!(job.base(), 0);
    let prepared = prepare_spill(&job).expect("prepared");
    assert_eq!(prepared.parts().body().as_ptr(), job.bytes().as_ptr());
    let loaded = check_prepared_spill(&prepared);
    assert_eq!(loaded.id(), reserve.id);
    assert_eq!(loaded.base(), job.base());
    let receipt = prepared.confirm();
    drop(job);
    assert_eq!(emulator.finish_spill(receipt), Finished::Accepted);
    assert_eq!(history(&mut emulator), before);
    assert_eq!(history(&mut emulator), history(&mut unconfirmed));

    let next = emulator
        .take_spill_job(
            Reserve {
                session: 1,
                generation: 2,
                id: 4,
            },
            512,
        )
        .expect("the next candidate");
    assert_eq!(next.base(), 256);
    assert_eq!(emulator.cancel_spill(next), Finished::Cancelled);
    assert_eq!(history(&mut emulator), before);
}

#[test]
fn store_finish_spill_records_descriptor_and_check_validates_it() {
    let mut store = store_of(800);
    let mut foreign = store_of(800);
    pack_all(&mut store);
    pack_all(&mut foreign);
    let before = block_storage(&store.blocks[0]);
    let reserve = Reserve {
        session: 5,
        generation: 6,
        id: 7,
    };
    let foreign_reserve = Reserve {
        session: 8,
        generation: 9,
        id: 10,
    };
    let job = store
        .take_spill_job(reserve, 512)
        .expect("the oldest block");
    let foreign_job = foreign
        .take_spill_job(foreign_reserve, 512)
        .expect("the foreign block");
    assert_eq!(foreign_job.identity.made, before.made);
    let prepared = prepare_spill(&job).expect("prepared");
    let foreign_receipt = prepare_spill(&foreign_job)
        .expect("foreign prepared")
        .confirm();
    assert!(store.spill.is_some());
    assert_eq!(store.finish_spill(foreign_receipt), Finished::Stale);
    assert!(
        store.spill.is_some(),
        "foreign receipt keeps the active cell"
    );
    assert_eq!(storage_in(store.blocks.iter(), before.made), before);
    assert!(store.take_spill_job(reserve, 512).is_none());

    let receipt = prepared.confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    let block = &store.blocks[0];
    let record = recorded_of(block).expect("the block keeps its record");
    assert_eq!(record.reserve, reserve);
    assert_eq!(record.descriptor.id, reserve.id);
    assert_eq!(record.descriptor.base, block.base);
    assert_eq!(usize::from(record.descriptor.lines), block.len());
    assert!(packed_bytes(block).is_some());
    store.check().expect("the recorded store is valid");
    drop(job);
}

#[test]
fn foreign_emulator_receipt_is_stale_and_keeps_the_cell() {
    let mut first = packed_emulator();
    let mut second = packed_emulator();
    let before = history(&mut first);
    let first_reserve = Reserve {
        session: 10,
        generation: 1,
        id: 10,
    };
    let second_reserve = Reserve {
        session: 20,
        generation: 1,
        id: 10,
    };
    let (first_job, first_receipt) = issued(&mut first, first_reserve, 512);
    let (second_job, second_receipt) = issued(&mut second, second_reserve, 512);
    assert_eq!(first_job.identity.made, 0);
    assert_eq!(second_job.identity.made, 0);
    assert_eq!(first.finish_spill(second_receipt), Finished::Stale);
    assert!(first.take_spill_job(first_reserve, 512).is_none());
    assert_eq!(first.finish_spill(first_receipt), Finished::Accepted);
    assert_eq!(history(&mut first), before);
}

#[test]
fn next_generation_receipt_is_stale_and_keeps_the_cell() {
    let mut first = packed_emulator();
    let mut second = packed_emulator();
    let first_reserve = Reserve {
        session: 10,
        generation: 1,
        id: 10,
    };
    let second_reserve = Reserve {
        session: 10,
        generation: 2,
        id: 10,
    };
    let (_, first_receipt) = issued(&mut first, first_reserve, 512);
    let (_, second_receipt) = issued(&mut second, second_reserve, 512);
    assert_eq!(first.finish_spill(second_receipt), Finished::Stale);
    assert!(first.take_spill_job(first_reserve, 512).is_none());
    assert_eq!(first.finish_spill(first_receipt), Finished::Accepted);
}

#[test]
fn old_attempt_receipt_is_stale_and_new_attempt_accepts() {
    let mut emulator = packed_emulator();
    let reserve = Reserve {
        session: 30,
        generation: 31,
        id: 32,
    };
    let job = emulator
        .take_spill_job(reserve, 512)
        .expect("the first attempt");
    let first_attempt = job.identity.attempt;
    let old_receipt = prepare_spill(&job).expect("prepared").confirm();
    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);

    let retry = emulator
        .take_spill_job(reserve, 512)
        .expect("the same block again");
    assert_eq!(retry.base(), 0);
    assert_eq!(
        retry.identity.attempt,
        first_attempt.checked_add(1).expect("next attempt")
    );
    let new_receipt = prepare_spill(&retry).expect("prepared retry").confirm();
    assert_eq!(emulator.finish_spill(old_receipt), Finished::Stale);
    assert!(emulator.take_spill_job(reserve, 512).is_none());
    assert_eq!(emulator.finish_spill(new_receipt), Finished::Accepted);
}

#[test]
fn receipt_after_set_aside_is_stale_and_close_frame_fragment_is_issued_again() {
    let mut store = store_of(256);
    pack_all(&mut store);
    let before = block_storage(&store.blocks[0]);
    let reserve = Reserve {
        session: 40,
        generation: 41,
        id: 42,
    };
    let job = store.take_spill_job(reserve, 0).expect("the oldest block");
    let receipt = prepare_spill(&job).expect("prepared").confirm();
    assert!(store.spill.is_some());
    store.set_aside(256);
    let active = store.spill.as_ref().expect("the spill cell stays occupied");
    assert!(active.identity == job.identity);
    assert_eq!(store.finish_spill(receipt), Finished::Stale);
    assert!(store.spill.is_none());
    drop(job);

    let pending = store.pending.as_ref().expect("the history is pending");
    assert_eq!(storage_in(pending.blocks.iter(), before.made), before);

    for number in 10..=20 {
        store.push(&[row_of(number)], 256 + number, None);
    }
    assert!(matches!(store.close_frame(10), Closed::Matched { .. }));
    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.blocks[0].base, 0);
    assert_eq!(store.blocks[0].front, 10);
    assert_eq!(store.blocks[0].end, 21);
    assert!(recorded_of(&store.blocks[0]).is_none());
    store.check().expect("the fragment store is valid");

    let again = store
        .take_spill_job(reserve, 0)
        .expect("a fragment without a record is issued again");
    assert_eq!(again.base(), 0);
    assert_eq!(store.cancel_spill(again), Finished::Cancelled);
}

#[test]
fn own_receipt_with_a_corrupted_descriptor_is_stale_and_keeps_the_block_plain() {
    reject_corrupted_receipt(|receipt, reserve| {
        receipt.descriptor.id = reserve.id + 1;
    });
    reject_corrupted_receipt(|receipt, _| {
        receipt.descriptor.base += 1;
    });
    reject_corrupted_receipt(|receipt, _| {
        receipt.descriptor.lines = 255;
    });

    let reserve = Reserve {
        session: 66,
        generation: 67,
        id: 68,
    };
    let (mut store, before, job, receipt) = issued_store(reserve);
    assert_eq!(job.identity.made, before.made);
    assert_eq!(receipt.descriptor.id, reserve.id);
    assert_eq!(receipt.descriptor.base, 0);
    assert_eq!(receipt.descriptor.lines, 256);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    store.check().expect("the untouched receipt is accepted");
}

#[test]
fn cancel_after_accepted_receipt_is_stale_and_next_reserve_issues_base_256() {
    let reserve = Reserve {
        session: 70,
        generation: 71,
        id: 72,
    };
    let next_reserve = Reserve {
        session: 70,
        generation: 71,
        id: 73,
    };
    let (mut store, before, job, receipt) = issued_store(reserve);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    let saved = recorded_of(&store.blocks[0]).expect("the first block has its record");
    assert_eq!(store.blocks[0].made, before.made);
    assert!(store.spill.is_none(), "acceptance frees the spill cell");
    assert_eq!(store.cancel_spill(job), Finished::Stale);
    assert!(store.spill.is_none(), "the cell stays free");
    assert_eq!(recorded_of(&store.blocks[0]), Some(saved));

    let next = store
        .take_spill_job(next_reserve, 0)
        .expect("the next block is issued");
    assert_eq!(next.base(), 256);
    assert_eq!(store.cancel_spill(next), Finished::Cancelled);
    assert!(store.spill.is_none());
    store.check().expect("the store invariants hold");
}

#[test]
fn cancel_of_old_job_leaves_the_same_reserve_retry_in_the_cell() {
    let reserve = Reserve {
        session: 80,
        generation: 81,
        id: 82,
    };
    let other_reserve = Reserve {
        session: 80,
        generation: 81,
        id: 83,
    };
    let (mut store, before, job, mut receipt) = issued_store(reserve);
    let first_identity = job.identity;
    receipt.descriptor.id = reserve.id + 1;
    assert!(
        receipt.identity == first_identity,
        "only descriptor.id was corrupted"
    );
    assert_eq!(store.finish_spill(receipt), Finished::Stale);
    assert!(store.spill.is_none(), "the rejected spill frees the cell");
    assert!(recorded_of(&store.blocks[0]).is_none());
    assert_eq!(storage_in(store.blocks.iter(), before.made), before);
    store.check().expect("the rejected store is valid");

    let retry = store
        .take_spill_job(reserve, 0)
        .expect("the same reserve retries the same block");
    assert_eq!(retry.base(), 0);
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
    let active = store
        .spill
        .as_ref()
        .expect("the retry occupies the spill cell");
    assert!(active.identity == retry.identity);
    assert_eq!(store.cancel_spill(job), Finished::Stale);
    let active = store
        .spill
        .as_ref()
        .expect("the retry remains in the spill cell");
    assert!(active.identity == retry.identity);
    assert!(store.take_spill_job(other_reserve, 0).is_none());
    let active = store
        .spill
        .as_ref()
        .expect("the retry still occupies the spill cell");
    assert!(active.identity == retry.identity);
    assert_eq!(store.cancel_spill(retry), Finished::Cancelled);
    assert!(store.spill.is_none(), "cancelling the retry frees the cell");
    store.check().expect("the store invariants hold");
}

#[test]
fn receipt_held_until_matched_close_frame_records_the_full_block() {
    let mut store = store_of(256);
    pack_all(&mut store);
    let before = block_storage(&store.blocks[0]);
    let reserve = Reserve {
        session: 120,
        generation: 121,
        id: 122,
    };
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    assert_eq!(job.base(), 0);
    assert!(receipt.identity == job.identity);

    store.set_aside(256);
    for number in 10..=20 {
        store.push(&[row_of(number)], 256 + number, None);
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: 256,
            changed: Vec::new(),
        }
    );
    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.lines(), 11);
    let block = &store.blocks[0];
    assert_eq!(block.base, 0);
    assert_eq!(block.front, 10);
    assert_eq!(block.end, 21);
    assert_eq!(block.made, before.made);
    assert_eq!(storage_in(store.blocks.iter(), before.made), before);
    let active = store.spill.as_ref().expect("the spill cell stays occupied");
    assert!(
        active.identity == job.identity,
        "the cell holds the issued attempt"
    );
    let expected: Vec<(u64, String)> = (10..=20)
        .map(|number| (number, format!("{number:04}")))
        .collect();
    let before_texts = line_texts(&store, 4);
    assert_eq!(before_texts, expected);

    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    assert!(store.spill.is_none(), "acceptance frees the spill cell");
    let block = &store.blocks[0];
    assert_eq!(block.base, 0);
    assert_eq!(block.front, 10);
    assert_eq!(block.end, 21);
    assert_eq!(block.len(), 256);
    let record = recorded_of(block).expect("the block has its record");
    assert_eq!(record.reserve, reserve);
    assert_eq!(record.descriptor.id, reserve.id);
    assert_eq!(record.descriptor.base, 0);
    assert_eq!(usize::from(record.descriptor.lines), 256);
    assert_eq!(
        packed_bytes(block).expect("packed bytes").as_ptr(),
        before.bytes
    );
    let after_texts = line_texts(&store, 4);
    assert_eq!(after_texts, expected);
    assert_eq!(after_texts, before_texts);
    store.check().expect("the accepted store is valid");

    assert!(store
        .take_spill_job(
            Reserve {
                session: 123,
                generation: 124,
                id: 125,
            },
            0,
        )
        .is_none());
    assert!(store.spill.is_none());
}

#[test]
fn permanent_refusal_skips_the_block_and_keeps_cancel_repeatable() {
    let mut store = store_of(512);
    pack_all(&mut store);
    let mut reference = store_of(512);
    pack_all(&mut reference);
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

    let raw_len = u32::try_from(unpack(job.bytes()).len()).expect("raw length");
    let refusal = prepare_within(&job, raw_len - 1)
        .err()
        .expect("the reduced limit refuses A");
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
