use super::super::tests::{line_texts, row_of, store_of};
use super::tests::{history, pack_emulator, stored_rows};
use crate::lines::block::tests::recorded_of;
use crate::lines::block::Recorded;
use crate::lines::tests::pack_all;
use crate::lines::{numbered_emulator, Closed, LineNo, LineStore};
use crate::record::{check_prepared_spill, prepare_spill};
use crate::{Finished, Receipt, Reserve, SpillJob};

fn store_issued(store: &mut LineStore, reserve: Reserve, keep: usize) -> (SpillJob, Receipt) {
    let job = store
        .take_spill_job(reserve, keep)
        .expect("an eligible spill job");
    let receipt = prepare_spill(&job).expect("prepared spill").confirm();
    (job, receipt)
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
    let mut store = store_of(256);
    assert_eq!(store.lines(), 256, "one full stored block without screen");
    pack_all(&mut store);
    let reserve = Reserve {
        session: 7,
        generation: 8,
        id: 9,
    };
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    let saved = recorded_of(&store.blocks[0]).expect("the block has its record");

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
    drop(job);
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
    let mut store = store_of(256);
    pack_all(&mut store);
    let reserve = Reserve {
        session: 50,
        generation: 51,
        id: 52,
    };
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);

    store.spill = Some(super::Spill {
        identity: super::Attempt {
            made: store.blocks[0].made,
            attempt: 99,
            reserve,
        },
    });
    assert!(
        store.check().is_err(),
        "recorded block cannot own spill cell"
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
    let mut store = store_of(256);
    pack_all(&mut store);
    let reserve = Reserve {
        session: 63,
        generation: 64,
        id: 65,
    };
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);
    for number in (0..255).rev() {
        let pulled = store.pull().expect("a held line is taken back");
        assert_eq!(pulled.number, number + 1);
    }
    assert_eq!(store.blocks.len(), 1);
    assert!(recorded_of(&store.blocks[0]).is_some());
    let last = store.pull().expect("the last held line is taken back");
    assert_eq!(last.number, 0);
    assert!(store.blocks.is_empty());
    store.check().expect("the emptied store is valid");
}

#[test]
fn close_frame_rewrite_drops_the_record() {
    let (store, _saved) = close_reprinted_run(Some(15));
    assert!(!store.blocks.is_empty());
    assert!(store
        .blocks
        .iter()
        .all(|block| recorded_of(block).is_none()));
    store.check().expect("the rewritten store is valid");
}
