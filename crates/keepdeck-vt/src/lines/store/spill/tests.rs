use std::ops::ControlFlow;

use super::super::tests::{row_of, store_of};
use crate::lines::block::tests::{packed_bytes, plain_headers, recorded_of};
use crate::lines::block::{Block, Recorded};
use crate::lines::line::LineHeader;
use crate::lines::pack::{pack, unpack};
use crate::lines::tests::{feed, pack_all};
use crate::lines::{numbered_emulator, LineStore};
use crate::record::{check_prepared_spill, prepare_spill, write_geometry, GeometryLine};
use crate::{Finished, LineNo, Receipt, Reserve, RowId, SpillJob, Toward, VtEmulator};

pub(super) fn pack_emulator(emulator: &mut VtEmulator) {
    while let Some(job) = emulator.take_pack_job() {
        emulator.install_packed(pack(&job));
    }
}

pub(super) fn store_issued(
    store: &mut LineStore,
    reserve: Reserve,
    keep: usize,
) -> (SpillJob, Receipt) {
    let job = store
        .take_spill_job(reserve, keep)
        .expect("an eligible spill job");
    let receipt = prepare_spill(&job).expect("prepared spill").confirm();
    (job, receipt)
}

pub(super) fn recorded_store(reserve: Reserve) -> (LineStore, Recorded) {
    let mut store = store_of(256);
    assert_eq!(store.lines(), 256, "one full stored block without screen");
    pack_all(&mut store);
    let (job, receipt) = store_issued(&mut store, reserve, 0);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);
    let saved = recorded_of(&store.blocks[0]).expect("the block has its record");
    (store, saved)
}

pub(super) fn assert_made_absent(store: &LineStore, made: u64) {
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

pub(super) fn history(emulator: &mut VtEmulator) -> Vec<(u64, String)> {
    let mut lines = Vec::new();
    emulator.scan(LineNo(0), Toward::Newer, |line, text| {
        lines.push((line.0, text.text().to_string()));
        ControlFlow::Continue(())
    });
    lines
}

pub(super) fn stored_rows(emulator: &VtEmulator) -> usize {
    let view = emulator.view();
    view.held() - view.visible_rows()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct BlockStorage {
    pub(super) made: u64,
    pub(super) headers: *const LineHeader,
    pub(super) bytes: *const u8,
}

pub(super) fn block_storage(block: &Block) -> BlockStorage {
    assert!(recorded_of(block).is_none(), "the block has no record");
    let headers = plain_headers(block).expect("plain headers");
    let bytes = packed_bytes(block).expect("packed bytes");
    assert!(!headers.is_empty(), "the original headers are non-empty");
    assert!(!bytes.is_empty(), "the packed bytes are non-empty");
    BlockStorage {
        made: block.made,
        headers: headers.as_ptr(),
        bytes: bytes.as_ptr(),
    }
}

pub(super) fn storage_in<'a>(
    mut blocks: impl Iterator<Item = &'a Block>,
    made: u64,
) -> BlockStorage {
    block_storage(
        blocks
            .find(|block| block.made == made)
            .expect("a block with the same made"),
    )
}

#[test]
fn vt_emulator_spills_and_cancels_the_oldest_block() {
    let mut emulator = numbered_emulator(1300);
    assert!(stored_rows(&emulator) >= 768, "enough store lines");
    pack_emulator(&mut emulator);
    let before = history(&mut emulator);
    let reserve = Reserve {
        session: 1,
        generation: 2,
        id: 3,
    };
    let job = emulator
        .take_spill_job(reserve, 512)
        .expect("the oldest block is eligible");
    assert_eq!(job.reserve(), reserve);
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    let attempt = job.identity.attempt;

    let prepared = prepare_spill(&job).expect("prepared");
    let parts = prepared.parts();
    assert_eq!(parts.body().as_ptr(), job.bytes().as_ptr());
    assert_eq!(
        parts.geometry(),
        write_geometry(job.geometry()).expect("geometry").as_slice()
    );
    let loaded = check_prepared_spill(&prepared);
    assert_eq!(loaded.id(), reserve.id);
    assert_eq!(loaded.base(), job.base());
    assert_eq!(loaded.as_bytes(), unpack(job.bytes()).as_ref());
    drop(prepared);
    assert_eq!(history(&mut emulator), before);

    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
    assert_eq!(history(&mut emulator), before);
    let retry = emulator
        .take_spill_job(
            Reserve {
                session: 1,
                generation: 2,
                id: 4,
            },
            512,
        )
        .expect("the same block is issued again");
    assert_eq!(retry.base(), 0);
    assert!(retry.identity.attempt > attempt, "a fresh attempt");
    assert_eq!(emulator.cancel_spill(retry), Finished::Cancelled);
    assert_eq!(history(&mut emulator), before);
}

#[test]
fn vt_emulator_closes_boundaries_and_keeps_one_spill_in_flight() {
    let mut emulator = numbered_emulator(1300);
    pack_emulator(&mut emulator);
    let stored = stored_rows(&emulator);
    assert!(stored >= 768, "enough stored lines");
    let reserve = Reserve {
        session: 5,
        generation: 6,
        id: 7,
    };
    assert!(emulator.take_spill_job(reserve, stored).is_none());
    assert!(emulator.take_spill_job(reserve, usize::MAX).is_none());
    let job = emulator
        .take_spill_job(reserve, 512)
        .expect("an eligible block");
    assert!(emulator.take_spill_job(reserve, 512).is_none());
    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
}

#[test]
fn vt_emulator_spill_selection_ignores_shown_windows() {
    let mut emulator = numbered_emulator(1300);
    pack_emulator(&mut emulator);
    emulator.show(
        1,
        8,
        RowId {
            line: LineNo(0),
            sub: 0,
        },
        3,
    );
    let job = emulator
        .take_spill_job(
            Reserve {
                session: 7,
                generation: 8,
                id: 9,
            },
            512,
        )
        .expect("a shown block is still eligible");
    assert_eq!(job.base(), 0);
    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
}

#[test]
fn vt_emulator_spills_main_history_under_the_alt_screen() {
    let mut emulator = numbered_emulator(1300);
    pack_emulator(&mut emulator);
    let before = history(&mut emulator);
    feed(&mut emulator, b"\x1b[?1049h");
    assert!(emulator.modes().alt_screen, "alt screen is active");
    let reserve = Reserve {
        session: 8,
        generation: 9,
        id: 10,
    };
    let job = emulator
        .take_spill_job(reserve, 512)
        .expect("main history is still available");
    assert_eq!(job.base(), 0);
    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
    feed(&mut emulator, b"\x1b[?1049l");
    assert_eq!(history(&mut emulator), before);
}

#[test]
fn vt_emulator_does_not_spill_while_lines_are_pending() {
    let mut emulator = numbered_emulator(1300);
    pack_emulator(&mut emulator);
    feed(&mut emulator, b"\x1b[3J");
    let reserve = Reserve {
        session: 10,
        generation: 11,
        id: 12,
    };
    assert!(emulator.take_spill_job(reserve, 0).is_none());
}

#[test]
fn foreign_emulator_cancel_is_stale_and_keeps_the_cell() {
    let mut first = numbered_emulator(1300);
    let mut second = numbered_emulator(1300);
    pack_emulator(&mut first);
    pack_emulator(&mut second);
    let first_reserve = Reserve {
        session: 20,
        generation: 1,
        id: 30,
    };
    let second_reserve = Reserve {
        session: 20,
        generation: 2,
        id: 30,
    };
    let first_job = first.take_spill_job(first_reserve, 512).expect("first job");
    let second_job = second
        .take_spill_job(second_reserve, 512)
        .expect("second job");
    assert_eq!(first_job.identity.made, second_job.identity.made);
    assert_eq!(first_job.identity.attempt, second_job.identity.attempt);
    assert_eq!(first.cancel_spill(second_job), Finished::Stale);
    assert!(first.take_spill_job(first_reserve, 512).is_none());
    assert_eq!(first.cancel_spill(first_job), Finished::Cancelled);
}

#[test]
fn store_spill_job_borrows_the_packed_body_and_attempt_grows() {
    let mut store = store_of(800);
    pack_all(&mut store);
    let reserve = Reserve {
        session: 40,
        generation: 41,
        id: 42,
    };
    assert!(store.take_spill_job(reserve, store.lines()).is_none());
    let job = store
        .take_spill_job(reserve, 512)
        .expect("the oldest block");
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    let before = block_storage(&store.blocks[0]);
    assert_eq!(job.bytes().as_ptr(), before.bytes);
    let first_attempt = job.identity.attempt;
    assert!(store.spill.is_some());
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
    assert!(
        store.spill.is_none(),
        "cancelling own attempt frees the cell"
    );
    let after = storage_in(store.blocks.iter(), before.made);
    assert_eq!(after, before);
    let retry = store
        .take_spill_job(
            Reserve {
                session: 40,
                generation: 41,
                id: 43,
            },
            512,
        )
        .expect("the same block again");
    assert_eq!(retry.base(), 0);
    assert!(retry.identity.attempt > first_attempt);
    assert_eq!(store.cancel_spill(retry), Finished::Cancelled);
}

#[test]
fn spill_boundary_counts_gaps_between_held_line_numbers() {
    let mut store = LineStore::new(usize::MAX, 4);
    for number in 0..256 {
        store.push(&[row_of(number)], number, None);
    }
    for number in 300..556 {
        store.push(&[row_of(number)], number, None);
    }
    assert_eq!(store.blocks.len(), 2);
    pack_all(&mut store);
    let reserve = Reserve {
        session: 50,
        generation: 51,
        id: 52,
    };
    assert!(store.take_spill_job(reserve, 257).is_none());
    let job = store
        .take_spill_job(reserve, 256)
        .expect("the fully older block");
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
}

#[test]
fn spill_boundary_counts_trimmed_front_and_end_lines() {
    let mut store = store_of(800);
    pack_all(&mut store);
    let first_geometry: Vec<GeometryLine> = plain_headers(&store.blocks[0])
        .expect("plain headers")
        .iter()
        .map(GeometryLine::from)
        .collect();
    store.set_limit(795);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks[0].front, 5);
    let job = store
        .take_spill_job(
            Reserve {
                session: 60,
                generation: 61,
                id: 62,
            },
            512,
        )
        .expect("front-trimmed block is eligible");
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    assert_eq!(job.geometry(), first_geometry.as_slice());
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);

    let mut store = store_of(512);
    pack_all(&mut store);
    let pulled = store.pull().expect("newest line is taken back");
    assert_eq!(pulled.number, 511);
    assert_eq!(store.blocks[1].end, 255);
    assert!(store
        .take_spill_job(
            Reserve {
                session: 60,
                generation: 61,
                id: 63,
            },
            256
        )
        .is_none());
    let job = store
        .take_spill_job(
            Reserve {
                session: 60,
                generation: 61,
                id: 64,
            },
            255,
        )
        .expect("block fully before the boundary");
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);

    let kept_end: u64 = (0..255)
        .map(|index| u64::from(store.blocks[1].arrival(index)))
        .sum();
    store.set_limit(usize::try_from(kept_end).expect("kept arrival"));
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.blocks[0].base, 256);
    assert_eq!(store.blocks[0].front, 0);
    assert_eq!(store.blocks[0].end, 255);
    let last_geometry: Vec<GeometryLine> = plain_headers(&store.blocks[0])
        .expect("plain headers")
        .iter()
        .map(GeometryLine::from)
        .collect();
    let job = store
        .take_spill_job(
            Reserve {
                session: 60,
                generation: 61,
                id: 65,
            },
            0,
        )
        .expect("end-trimmed block still spills its full geometry");
    assert_eq!(job.base(), 256);
    assert_eq!(job.geometry().len(), 256);
    assert_eq!(job.geometry(), last_geometry.as_slice());
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
}

#[test]
fn spill_attempt_does_not_wrap_after_maximum() {
    let mut store = store_of(800);
    pack_all(&mut store);
    store.attempt = u64::MAX - 1;
    let reserve = Reserve {
        session: 70,
        generation: 71,
        id: 72,
    };
    let job = store
        .take_spill_job(reserve, 512)
        .expect("one last attempt");
    assert_eq!(job.identity.attempt, u64::MAX);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
    assert!(store.take_spill_job(reserve, 512).is_none());
    assert_eq!(store.attempt, u64::MAX);
    assert!(store.spill.is_none());
}
