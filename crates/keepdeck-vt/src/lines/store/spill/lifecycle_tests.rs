use std::sync::Arc;

use super::super::tests::{cached, line_texts, row_of, scanned, store_of};
use super::super::{clipped_end, Clip};
use super::tests::{
    assert_made_absent, history, pack_emulator, recorded_store, store_issued, stored_rows,
};
use crate::lines::block::tests::{
    held_lines_ptr, held_start, index_owners, packed_bytes, packed_owner, recorded_index_ptr,
    recorded_of,
};
use crate::lines::block::Recorded;
use crate::lines::pack::{Source, Unpacked};
use crate::lines::tests::pack_all;
use crate::lines::{numbered_emulator, Closed, LineNo, LineStore};
use crate::record::{check_prepared_spill, prepare_spill};
use crate::{Finished, Reserve, SpillJob};

mod fragments;

fn issued_block(reserve: Reserve) -> (LineStore, SpillJob) {
    let mut store = store_of(256);
    pack_all(&mut store);
    let job = store
        .take_spill_job(reserve, 0)
        .expect("the single packed block is issued");
    assert_eq!(job.base(), 0);
    (store, job)
}

fn cancel_checked(store: &mut LineStore, job: SpillJob) {
    let active = store.spill.as_ref().expect("the spill cell is occupied");
    assert!(
        active.identity == job.identity,
        "the occupied attempt matches the issued job"
    );
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
    assert!(store.spill.is_none(), "cancelling the job frees its cell");
}

fn issue_and_cancel(store: &mut LineStore, reserve: Reserve, base: u64) -> u64 {
    let job = store
        .take_spill_job(reserve, 0)
        .expect("a packed block is issued");
    assert_eq!(job.reserve(), reserve);
    assert_eq!(job.base(), base);
    let made = job.identity.made;
    cancel_checked(store, job);
    store.check().expect("the store invariants hold");
    made
}

fn push_lines(store: &mut LineStore, numbers: impl IntoIterator<Item = u64>) {
    for number in numbers {
        store.push(&[row_of(number)], number, None);
    }
}

fn filled_cache(store: &mut LineStore) -> (u64, Vec<u8>) {
    let made = store.blocks[0].made;
    let bytes = packed_bytes(&store.blocks[0])
        .expect("the block is packed")
        .to_vec();
    let _ = scanned(store);
    assert!(matches!(
        store.cache.peek(made, Source::Packed(&bytes)),
        Unpacked::Bytes(_)
    ));
    (made, bytes)
}

fn assert_old_block_gone(store: &LineStore, made: u64) {
    assert_made_absent(store, made);
    assert!(store
        .blocks
        .iter()
        .chain(
            store
                .pending
                .iter()
                .flat_map(|pending| pending.blocks.iter())
        )
        .all(|block| recorded_of(block).is_none()));
}

fn assert_cache_forgotten(store: &LineStore, made: u64, bytes: &[u8]) {
    assert!(matches!(
        store.cache.peek(made, Source::Packed(bytes)),
        Unpacked::Owned(_)
    ));
}

#[test]
fn accepted_record_survives_front_trim_through_emulator() {
    let mut emulator = numbered_emulator(257);
    assert_eq!(stored_rows(&emulator), 256, "one full block without screen");
    pack_emulator(&mut emulator);
    let job = emulator
        .take_spill_job(
            Reserve {
                session: 1,
                generation: 2,
                id: 3,
            },
            0,
        )
        .expect("the single block");
    let receipt = prepare_spill(&job).expect("prepared").confirm();
    assert_eq!(emulator.finish_spill(receipt), Finished::Accepted);
    emulator.set_history_limit(255);
    let after = history(&mut emulator);
    assert!(!after.iter().any(|(line, _)| *line == 0));
    assert!(after
        .iter()
        .any(|(line, text)| *line == 1 && text == "0001"));
}

#[test]
fn accepted_record_stays_on_trimmed_block_and_check_is_green() {
    let mut store = store_of(256);
    assert_eq!(store.lines(), 256, "one full stored block without screen");
    pack_all(&mut store);
    let reserve = Reserve {
        session: 4,
        generation: 5,
        id: 6,
    };
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    let saved = recorded_of(&store.blocks[0]).expect("the block has its record");
    store.set_limit(255);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks[0].front, 1);
    assert_eq!(store.blocks[0].base, 0);
    assert_eq!(recorded_of(&store.blocks[0]), Some(saved));
    assert_eq!(store.lines(), 255);
    store.check().expect("the trimmed store is valid");
    assert!(store.take_spill_job(reserve, 0).is_none());
    drop(job);
}

fn close_reprinted_run(changed_line: Option<u64>) -> (LineStore, Recorded) {
    let reserve = Reserve {
        session: 7,
        generation: 8,
        id: 9,
    };
    let (mut store, saved) = recorded_store(reserve);
    let cache_info = changed_line.map(|_| {
        let (made, _) = filled_cache(&mut store);
        let block = &store.blocks[0];
        (
            made,
            recorded_index_ptr(block).expect("recorded index"),
            Arc::as_ptr(packed_owner(block).expect("packed owner")),
            packed_bytes(block).expect("packed bytes").as_ptr(),
        )
    });
    let unchanged = if changed_line.is_none() {
        let block = &store.blocks[0];
        Some((
            block.made,
            recorded_index_ptr(block).expect("recorded index"),
            held_lines_ptr(block).expect("held lines"),
            Arc::as_ptr(packed_owner(block).expect("packed owner")),
            packed_bytes(block).expect("packed bytes").as_ptr(),
        ))
    } else {
        None
    };

    store.set_aside(256);
    for number in 10..=20 {
        let rows = if Some(number) == changed_line {
            vec![row_of(999)]
        } else {
            vec![row_of(number)]
        };
        store.push(&rows, 256 + number, None);
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: 256,
            changed: changed_line.into_iter().map(LineNo).collect(),
        }
    );
    let expected: Vec<(u64, String)> = (10..=20)
        .map(|number| {
            let shown = if Some(number) == changed_line {
                999
            } else {
                number
            };
            (number, format!("{:04}", shown % 10_000))
        })
        .collect();
    assert_eq!(line_texts(&store, 4), expected);
    if let Some((made, index_at, owner_at, bytes_at)) = cache_info {
        assert_eq!(store.blocks.len(), 3, "two fragments and one plain line");
        let first = &store.blocks[0];
        assert_eq!((first.base, first.front, first.end), (0, 10, 15));
        assert_eq!(first.made, made);
        assert_eq!(held_start(first), Some(10));
        assert_eq!(recorded_of(first), Some(saved));
        let plain = &store.blocks[1];
        assert_eq!((plain.base, plain.front, plain.end), (15, 0, 1));
        assert!(recorded_of(plain).is_none());
        let second = &store.blocks[2];
        assert_eq!((second.base, second.front, second.end), (0, 16, 21));
        assert_eq!(second.made, made);
        assert_eq!(held_start(second), Some(16));
        assert_eq!(recorded_of(second), Some(saved));

        assert_eq!(recorded_index_ptr(first), Some(index_at));
        assert_eq!(recorded_index_ptr(second), Some(index_at));
        assert_eq!(index_owners(first), Some(2), "two record owners");
        assert_eq!(index_owners(second), Some(2), "two record owners");
        let first_packed = packed_owner(first).expect("first packed owner");
        let second_packed = packed_owner(second).expect("second packed owner");
        assert!(Arc::ptr_eq(first_packed, second_packed));
        assert_eq!(Arc::as_ptr(first_packed), owner_at);
        assert_eq!(Arc::strong_count(first_packed), 2, "two packed owners");
        assert_eq!(
            packed_bytes(first).expect("first packed bytes").as_ptr(),
            bytes_at
        );
        assert_eq!(
            packed_bytes(second).expect("second packed bytes").as_ptr(),
            bytes_at
        );
        assert!(cached(&store), "the shared body stays cached");
        store.check().expect("the fragment store is valid");
    }
    if let Some((made, index_at, lines_at, owner_at, bytes_at)) = unchanged {
        assert_eq!(store.blocks.len(), 1);
        let block = &store.blocks[0];
        assert_eq!(block.made, made);
        assert_eq!(block.base, 0);
        assert_eq!(block.front, 10);
        assert_eq!(block.end, 21);
        assert_eq!(recorded_of(block), Some(saved));
        assert_eq!(index_owners(block), Some(1), "one owner of the record");
        assert_eq!(recorded_index_ptr(block).expect("recorded index"), index_at);
        assert_eq!(held_lines_ptr(block).expect("held lines"), lines_at);
        assert_eq!(
            Arc::as_ptr(packed_owner(block).expect("packed owner")),
            owner_at
        );
        assert_eq!(
            packed_bytes(block).expect("packed bytes").as_ptr(),
            bytes_at
        );
        assert_eq!(line_texts(&store, 4), expected);
        store
            .check()
            .expect("the unchanged fragment store is valid");
    }
    (store, saved)
}

#[test]
fn accepted_record_stays_when_close_frame_keeps_an_unchanged_run() {
    let (mut store, saved) = close_reprinted_run(None);
    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.blocks[0].base, 0);
    assert_eq!(store.blocks[0].front, 10);
    assert_eq!(store.blocks[0].end, 21);
    assert_eq!(recorded_of(&store.blocks[0]), Some(saved));
    assert_eq!(index_owners(&store.blocks[0]), Some(1), "one record owner");
    store.check().expect("the fragment store is valid");
    assert!(store
        .take_spill_job(
            Reserve {
                session: 7,
                generation: 8,
                id: 9,
            },
            0,
        )
        .is_none());
}

#[test]
fn taken_job_still_accepts_after_front_trim() {
    let mut emulator = numbered_emulator(257);
    assert_eq!(stored_rows(&emulator), 256, "one full block without screen");
    pack_emulator(&mut emulator);
    let job = emulator
        .take_spill_job(
            Reserve {
                session: 10,
                generation: 11,
                id: 12,
            },
            0,
        )
        .expect("the single block");
    emulator.set_history_limit(255);
    let prepared = prepare_spill(&job).expect("prepared after trim");
    let receipt = prepared.confirm();
    assert_eq!(emulator.finish_spill(receipt), Finished::Accepted);
    let after = history(&mut emulator);
    assert!(!after.iter().any(|(line, _)| *line == 0));
    assert!(after
        .iter()
        .any(|(line, text)| *line == 1 && text == "0001"));
}

#[test]
fn taken_job_records_the_full_block_after_front_trim_in_store() {
    let mut store = store_of(256);
    assert_eq!(store.lines(), 256, "one full stored block without screen");
    pack_all(&mut store);
    let job = store
        .take_spill_job(
            Reserve {
                session: 13,
                generation: 14,
                id: 15,
            },
            0,
        )
        .expect("the single block");
    store.set_limit(255);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks[0].front, 1);
    let prepared = prepare_spill(&job).expect("prepared after trim");
    let loaded = check_prepared_spill(&prepared);
    assert_eq!(loaded.base(), 0);
    let receipt = prepared.confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    let block = &store.blocks[0];
    assert_eq!(block.base, 0);
    assert_eq!(block.front, 1);
    assert_eq!(block.len(), 256);
    let record = recorded_of(block).expect("record on full block");
    assert_eq!(record.descriptor.base, 0);
    assert_eq!(usize::from(record.descriptor.lines), 256);
    assert_eq!(store.first(), Some(1));
    store.check().expect("the trimmed store is valid");
    assert!(store
        .take_spill_job(
            Reserve {
                session: 13,
                generation: 14,
                id: 16,
            },
            0
        )
        .is_none());
}

#[test]
fn evict_all_makes_receipt_stale_and_frees_the_cell() {
    let mut store = store_of(256);
    pack_all(&mut store);
    let reserve = Reserve {
        session: 20,
        generation: 21,
        id: 22,
    };
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    store.evict_all();
    assert_eq!(store.finish_spill(receipt), Finished::Stale);
    assert!(store.spill.is_none());
    assert!(store.blocks.is_empty());
    drop(job);
    store.check().expect("the emptied store is valid");

    for number in 0..256 {
        store.push(&[row_of(number)], number, None);
    }
    pack_all(&mut store);
    let next = store
        .take_spill_job(
            Reserve {
                session: 20,
                generation: 21,
                id: 23,
            },
            0,
        )
        .expect("a new spill works after eviction");
    assert_eq!(next.base(), 0);
    assert_eq!(store.cancel_spill(next), Finished::Cancelled);
}

#[test]
fn accepted_block_loses_its_record_in_ed3_and_late_receipt_is_stale() {
    let mut store = store_of(256);
    pack_all(&mut store);
    let reserve = Reserve {
        session: 30,
        generation: 31,
        id: 32,
    };
    let job = store.take_spill_job(reserve, 0).expect("the single block");
    let first_prepared = prepare_spill(&job).expect("first preparation");
    let late_prepared = prepare_spill(&job).expect("late preparation");
    let first_receipt = first_prepared.confirm();
    assert_eq!(store.finish_spill(first_receipt), Finished::Accepted);
    assert!(recorded_of(&store.blocks[0]).is_some());

    store.set_aside(256);
    assert!(matches!(store.close_frame(3), Closed::Unmatched));
    assert!(store.blocks.is_empty());
    assert!(store.pending.is_none());
    store.check().expect("the emptied store is valid");

    let late_receipt = late_prepared.confirm();
    assert_eq!(store.finish_spill(late_receipt), Finished::Stale);
    drop(job);
}

#[test]
fn check_rejects_a_spill_cell_pointing_to_a_recorded_block() {
    let reserve = Reserve {
        session: 50,
        generation: 51,
        id: 52,
    };
    let (mut store, saved) = recorded_store(reserve);
    store.check().expect("the recorded state is valid");
    let made = store.blocks[0].made;
    store.spill = Some(super::Spill {
        identity: super::Attempt {
            made,
            attempt: store.attempt,
            reserve: saved.reserve,
        },
    });
    assert_eq!(
        store
            .check()
            .expect_err("the recorded block cannot own a spill cell"),
        format!("spill cell points to a recorded block {made}")
    );
    store.spill = None;
    store.check().expect("the valid state passes");
}

#[test]
fn evicting_the_last_recorded_line_drops_the_record() {
    let mut store = store_of(256);
    pack_all(&mut store);
    let reserve = Reserve {
        session: 60,
        generation: 61,
        id: 62,
    };
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);
    store.set_limit(0);
    assert_eq!(store.fit(0), 0);
    assert!(store.blocks.is_empty());
    assert!(store.spill.is_none());
    store.check().expect("the emptied store is valid");
}

#[test]
fn pulling_the_last_recorded_line_drops_the_record() {
    let reserve = Reserve {
        session: 63,
        generation: 64,
        id: 65,
    };
    let (mut store, _saved) = recorded_store(reserve);
    let (made, bytes) = filled_cache(&mut store);
    for number in (0..255).rev() {
        let pulled = store.pull().expect("a held line is taken back");
        assert_eq!(pulled.number, number + 1);
    }
    assert_eq!(store.blocks.len(), 1);
    assert!(recorded_of(&store.blocks[0]).is_some());
    let last = store.pull().expect("the last held line is taken back");
    assert_eq!(last.number, 0);
    assert!(store.blocks.is_empty());
    assert_old_block_gone(&store, made);
    assert_cache_forgotten(&store, made, &bytes);
    store.check().expect("the emptied store is valid");
}

#[test]
fn evict_all_drops_the_record_and_cache() {
    let reserve = Reserve {
        session: 70,
        generation: 71,
        id: 72,
    };
    let (mut store, _saved) = recorded_store(reserve);
    let (made, bytes) = filled_cache(&mut store);
    store.evict_all();
    assert!(store.blocks.is_empty());
    assert_old_block_gone(&store, made);
    assert_cache_forgotten(&store, made, &bytes);
    store.check().expect("the emptied store is valid");
}

#[test]
fn close_frame_without_same_drops_the_record_and_keeps_the_plain_block() {
    let mut store = store_of(300);
    pack_all(&mut store);
    let reserve = Reserve {
        session: 11,
        generation: 12,
        id: 13,
    };
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);
    assert!(recorded_of(&store.blocks[0]).is_some());
    assert!(recorded_of(&store.blocks[1]).is_none());
    let plain_made = store.blocks[1].made;

    let (made, bytes) = filled_cache(&mut store);
    store.set_aside(300);
    for (number, row) in (300..=310).zip((9250..=9255).chain(256..=260)) {
        store.push(&[row_of(row)], number, None);
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: 300,
            changed: (250..=255).map(LineNo).collect(),
        }
    );
    assert_eq!(store.first(), Some(250));
    assert_eq!(store.lines(), 11);
    for line in 0..300 {
        assert_eq!(
            store.holds(line),
            (250..=260).contains(&line),
            "holds {line}"
        );
    }
    let expected: Vec<(u64, String)> = (250..=255)
        .map(|number| (number, format!("{:04}", 9250 + number - 250)))
        .chain((256..=260).map(|number| (number, format!("{:04}", number))))
        .collect();
    assert_eq!(line_texts(&store, 4), expected);

    assert_old_block_gone(&store, made);
    assert_cache_forgotten(&store, made, &bytes);
    let kept = store
        .blocks
        .iter()
        .find(|block| block.made == plain_made)
        .expect("the plain block is kept");
    assert_eq!((kept.base, kept.front, kept.end), (256, 0, 5));
    assert_eq!(
        store
            .blocks
            .iter()
            .filter(|block| block.made == plain_made)
            .count(),
        1
    );
    store.check().expect("the rewritten store is valid");
}

#[test]
fn close_frame_reprint_splits_the_record_into_fragments() {
    let (store, _saved) = close_reprinted_run(Some(15));
    let clip = Clip {
        k: 2,
        free: 0,
        owed: 0,
    };
    assert_eq!(
        clipped_end(Some(clip), &store.blocks, &store.blocks[0], 14),
        None,
        "an earlier fragment does not take the last block's deferred cut"
    );
    assert_eq!(
        clipped_end(Some(clip), &store.blocks, &store.blocks[2], 20),
        Some(2),
        "the last fragment's last line takes the deferred cut"
    );
    store.check().expect("the fragment store is valid");
}

#[test]
fn cancel_during_pending_survives_matched_close_frame() {
    let reserve = Reserve {
        session: 90,
        generation: 91,
        id: 92,
    };
    let next_reserve = Reserve {
        session: 93,
        generation: 94,
        id: 95,
    };
    let (mut store, job) = issued_block(reserve);
    let made = job.identity.made;
    store.set_aside(256);
    assert!(store.has_pending(), "the history is set aside");
    assert!(store.blocks.is_empty(), "no block is active while pending");
    assert_eq!(store.lines(), 0, "no active line is held while pending");

    cancel_checked(&mut store, job);
    assert!(
        store.has_pending(),
        "cancellation leaves the history pending"
    );
    assert!(store.spill.is_none(), "the spill cell is free");
    assert_eq!(store.lines(), 0, "still no active lines are held");
    assert!(
        store.take_spill_job(next_reserve, 0).is_none(),
        "no block is issued while the history is pending"
    );
    assert!(
        store.spill.is_none(),
        "the refused take leaves the cell free"
    );
    assert!(
        store.has_pending(),
        "the refused take keeps the history pending"
    );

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
    assert!(!store.has_pending());
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!(block.made, made);
    assert_eq!(block.base, 0);
    assert_eq!(block.front, 10);
    assert_eq!(block.end, 21);
    assert!(recorded_of(block).is_none());

    let again_made = issue_and_cancel(&mut store, next_reserve, 0);
    assert_eq!(again_made, made);
}

#[test]
fn cancel_after_evict_all_allows_a_fresh_block_at_base_zero() {
    let reserve = Reserve {
        session: 100,
        generation: 101,
        id: 102,
    };
    let next_reserve = Reserve {
        session: 103,
        generation: 104,
        id: 105,
    };
    let (mut store, job) = issued_block(reserve);
    store.evict_all();
    assert!(store.blocks.is_empty(), "evict_all removes the block");
    assert_eq!(store.lines(), 0);
    assert!(!store.has_pending());
    cancel_checked(&mut store, job);
    assert!(store.spill.is_none(), "the spill cell is free");

    push_lines(&mut store, 0..256);
    pack_all(&mut store);
    issue_and_cancel(&mut store, next_reserve, 0);
}

#[test]
fn cancel_after_unmatched_close_frame_allows_a_fresh_block_at_base_256() {
    let reserve = Reserve {
        session: 110,
        generation: 111,
        id: 112,
    };
    let next_reserve = Reserve {
        session: 113,
        generation: 114,
        id: 115,
    };
    let (mut store, job) = issued_block(reserve);
    store.set_aside(256);
    assert_eq!(store.close_frame(3), Closed::Unmatched);
    assert!(!store.has_pending(), "the pending history is gone");
    assert!(store.blocks.is_empty(), "no block remains");
    assert_eq!(store.lines(), 0);

    cancel_checked(&mut store, job);
    assert!(store.spill.is_none(), "the spill cell is free");
    push_lines(&mut store, 256..512);
    pack_all(&mut store);
    issue_and_cancel(&mut store, next_reserve, 256);
}
