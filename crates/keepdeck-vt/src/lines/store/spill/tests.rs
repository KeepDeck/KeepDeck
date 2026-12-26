use std::ops::ControlFlow;

use super::super::tests::{fragment_stores, row_of, store_of};
use crate::lines::block::tests::{packed_bytes, plain_headers, recorded_of};
use crate::lines::block::{Block, Recorded};
use crate::lines::line::LineHeader;
use crate::lines::pack::{pack, unpack, unpack_count, Unpacked};
use crate::lines::tests::{feed, pack_all};
use crate::lines::{numbered_emulator, Closed, Descriptor, LineStore, LineText};
use crate::record::{
    check_prepared_spill, load, load_geometry, prepare_spill, write_geometry, write_reservation,
    Error, GeometryLine, PreparedSpill,
};
use crate::{
    Finished, LineNo, ProtectedTail, ReadFinish, Receipt, Reserve, RowId, SpillJob, SpillOutcome,
    Toward, VtEmulator,
};

pub(super) fn pack_emulator(emulator: &mut VtEmulator) {
    while let Some(job) = emulator.take_pack_job() {
        emulator.install_packed(pack(&job));
    }
}

struct Sections {
    descriptor: Descriptor,
    prefix: Vec<u8>,
    geometry: Vec<u8>,
    body: Vec<u8>,
}

impl Sections {
    fn of(prepared: &PreparedSpill<'_>) -> Self {
        let parts = prepared.parts();
        Self {
            descriptor: *parts.descriptor(),
            prefix: parts.prefix().to_vec(),
            geometry: parts.geometry().to_vec(),
            body: parts.body().to_vec(),
        }
    }
}

fn accepted_sections(reserve: Reserve) -> (VtEmulator, Sections) {
    let mut emulator = numbered_emulator(1300);
    pack_emulator(&mut emulator);
    let job = emulator
        .take_spill_job(reserve, 512)
        .expect("an eligible spill job");
    let prepared = prepare_spill(&job).expect("prepared spill");
    let sections = Sections::of(&prepared);
    let receipt = prepared.confirm();
    drop(job);
    assert_eq!(emulator.finish_spill(receipt), Finished::Accepted);
    (emulator, sections)
}

fn accepted_emulator(reserve: Reserve) -> (VtEmulator, Descriptor) {
    let (emulator, sections) = accepted_sections(reserve);
    (emulator, sections.descriptor)
}

fn accepted_store_sections(reserve: Reserve) -> (LineStore, Sections) {
    let mut store = store_of(256);
    assert_eq!(store.lines(), 256, "one full stored block without screen");
    pack_all(&mut store);
    let job = store
        .take_spill_job(reserve, 0)
        .expect("an eligible spill job");
    let prepared = prepare_spill(&job).expect("prepared spill");
    let sections = Sections::of(&prepared);
    let receipt = prepared.confirm();
    drop(job);
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    (store, sections)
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
    let (store, _) = accepted_store_sections(reserve);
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

/// Block `at`'s serial and oldest held line, as the window facts name it.
fn held(store: &LineStore, at: usize) -> (u64, LineNo) {
    let block = &store.blocks[at];
    (block.made, LineNo(block.number(block.front)))
}

/// Takes the body `(made, first)` by the protected tail `protected` for
/// `rows` rows, and tells whether the budget was asked.
fn take_by_tail(
    store: &mut LineStore,
    id: u64,
    (made, first): (u64, LineNo),
    rows: usize,
    protected: ProtectedTail,
) -> (SpillOutcome<u64>, bool) {
    let reserve = Reserve {
        session: 70,
        generation: 71,
        id,
    };
    let mut asked = false;
    let outcome =
        store.take_spill_job_for_with(reserve, made, first, rows, protected, |estimate| {
            asked = true;
            Some(estimate)
        });
    (outcome, asked)
}

/// The block a targeted take found, given back.
fn issued_base(store: &mut LineStore, outcome: SpillOutcome<u64>) -> u64 {
    let SpillOutcome::Issued { job, .. } = outcome else {
        panic!("a block taken");
    };
    let base = job.base();
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
    base
}

#[test]
fn a_targeted_take_goes_by_the_tail_it_was_chosen_by_while_that_is_current() {
    let mut store = store_of(800);
    pack_all(&mut store);
    let width = store.width();
    let (older, inside) = (held(&store, 0), held(&store, 1));
    let tail = store.protected_tail(width, 300).expect("a tail");
    assert_eq!(tail, ProtectedTail::Crossing { first: LineNo(256) });

    // The block wholly before the tail's first line goes; the one it
    // begins in does not, and the budget is not asked for it.
    let (outcome, _) = take_by_tail(&mut store, 1, older, 300, tail);
    assert_eq!(issued_base(&mut store, outcome), 0);
    let (outcome, asked) = take_by_tail(&mut store, 2, inside, 300, tail);
    assert!(matches!(outcome, SpillOutcome::NoJob) && !asked);

    // A tail that is no longer the current one takes nothing.
    let moved = ProtectedTail::Between {
        first: Some(LineNo(512)),
    };
    let (outcome, asked) = take_by_tail(&mut store, 3, older, 300, moved);
    assert!(matches!(outcome, SpillOutcome::NoJob) && !asked, "a moved tail");
    // 288 rows end where the tail begins after the newest two blocks.
    let (outcome, asked) = take_by_tail(&mut store, 4, older, 288, tail);
    assert!(matches!(outcome, SpillOutcome::NoJob) && !asked, "other rows");
    assert!(store.spill.is_none());

    // With no line protected the block the tail began in goes too.
    let none = store.protected_tail(width, 0).expect("no tail");
    assert_eq!(none, ProtectedTail::Between { first: None });
    let (outcome, _) = take_by_tail(&mut store, 5, inside, 0, none);
    assert_eq!(issued_base(&mut store, outcome), 256);

    // With every held line protected, nothing goes, the first block's
    // start trimmed or not.
    let all = store.protected_tail(width, 800).expect("every line");
    assert_eq!(all.first(), Some(LineNo(0)));
    let (outcome, asked) = take_by_tail(&mut store, 6, older, 800, all);
    assert!(matches!(outcome, SpillOutcome::NoJob) && !asked);
    store.set_limit(795);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks[0].front, 5);
    let all = store.protected_tail(width, 795).expect("every line left");
    assert_eq!(all.first(), Some(LineNo(5)));
    let trimmed = held(&store, 0);
    assert_eq!(trimmed, (older.0, LineNo(5)));
    let (outcome, asked) = take_by_tail(&mut store, 7, trimmed, 795, all);
    assert!(matches!(outcome, SpillOutcome::NoJob) && !asked);

    // The trimmed block still goes whole before the tail.
    let tail = store.protected_tail(width, 300).expect("a tail");
    assert_eq!(tail.first(), Some(LineNo(256)));
    let (outcome, _) = take_by_tail(&mut store, 8, trimmed, 300, tail);
    assert_eq!(issued_base(&mut store, outcome), 0);
}

#[test]
fn a_targeted_take_finds_its_block_by_its_first_line_and_takes_no_other() {
    let mut store = store_of(800);
    pack_all(&mut store);
    let none = store.protected_tail(store.width(), 0).expect("no tail");
    let ((older, oldest), (newer, _)) = (held(&store, 0), held(&store, 1));
    let mut id = 80;
    let mut nothing = |store: &mut LineStore, body, why: &str| {
        id += 1;
        let (outcome, asked) = take_by_tail(store, id, body, 0, none);
        assert!(matches!(outcome, SpillOutcome::NoJob) && !asked, "{why}");
        assert!(store.spill.is_none(), "{why}: the cell left free");
    };

    // A line held by another block, or by none, names no block to take,
    // and that other block is not taken in its place.
    nothing(&mut store, (older, LineNo(300)), "a line of the next block");
    nothing(&mut store, (newer, oldest), "a line of the block before");
    nothing(&mut store, (older, LineNo(10_000)), "a line not held");
    let (outcome, _) = take_by_tail(&mut store, 90, (older, oldest), 0, none);
    assert_eq!(issued_base(&mut store, outcome), 0);

    // Its start trimmed, the block is found by its first line left, and
    // by no line that went.
    store.set_limit(795);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks[0].front, 5);
    nothing(&mut store, (older, oldest), "a line trimmed");
    let trimmed = held(&store, 0);
    assert_eq!(trimmed, (older, LineNo(5)));
    let (outcome, _) = take_by_tail(&mut store, 91, trimmed, 0, none);
    assert_eq!(issued_base(&mut store, outcome), 0);

    // The history set aside for a frame gives no block.
    store.set_aside(800);
    nothing(&mut store, (older, LineNo(5)), "the history pending");
}

#[test]
fn a_take_reserves_what_the_record_prepared_for_its_job_takes() {
    let mut store = store_of(800);
    pack_all(&mut store);
    let none = store.protected_tail(store.width(), 0).expect("no tail");
    let body = held(&store, 1);
    let (outcome, asked) = take_by_tail(&mut store, 95, body, 0, none);
    let SpillOutcome::Issued { job, token } = outcome else {
        panic!("the block taken");
    };
    assert!(asked);
    let prepared = prepare_spill(&job).expect("prepared spill");
    assert_eq!(
        Ok(token),
        write_reservation(prepared.parts().descriptor()),
        "the estimate asked is the prepared record's, exactly"
    );
    drop(prepared);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
}

#[test]
fn read_job_issues_descriptor_blocks_a_second_and_reissues_after_cancel() {
    let reserve = Reserve {
        session: 80,
        generation: 81,
        id: 82,
    };
    let (mut emulator, descriptor) = accepted_emulator(reserve);
    let job = emulator
        .take_read_job(reserve)
        .expect("the accepted record is issued");
    assert_eq!(job.reserve(), reserve);
    assert_eq!(job.descriptor(), descriptor);
    assert!(emulator.take_read_job(reserve).is_none());
    {
        let copy = job;
        assert_eq!(copy.descriptor(), descriptor);
    }
    assert!(
        emulator.take_read_job(reserve).is_none(),
        "dropping a copy leaves the cell occupied"
    );
    assert!(emulator.cancel_read(job));
    assert!(!emulator.cancel_read(job));
    let next = emulator
        .take_read_job(reserve)
        .expect("the record is issued again");
    assert_eq!(next.reserve(), reserve);
    assert_eq!(next.descriptor(), descriptor);
    assert!(emulator.cancel_read(next));
}

#[test]
fn late_copy_and_a_foreign_session_leave_the_new_read_request_in_place() {
    let reserve = Reserve {
        session: 1,
        generation: 2,
        id: 3,
    };
    let (mut first, descriptor) = accepted_emulator(reserve);
    let old = first.take_read_job(reserve).expect("first read request");
    assert!(first.cancel_read(old));
    let fresh = first.take_read_job(reserve).expect("fresh read request");
    assert!(!first.cancel_read(old), "late copy is stale");
    assert!(
        first.take_read_job(reserve).is_none(),
        "late copy did not clear the fresh request"
    );

    let foreign_reserve = Reserve {
        session: 9,
        generation: 2,
        id: 3,
    };
    let (mut foreign, foreign_descriptor) = accepted_emulator(foreign_reserve);
    assert_eq!(foreign_descriptor, descriptor);
    let dummy = foreign
        .take_read_job(foreign_reserve)
        .expect("foreign first request");
    assert!(foreign.cancel_read(dummy));
    let foreign_job = foreign
        .take_read_job(foreign_reserve)
        .expect("foreign request");
    assert_eq!(foreign_job.identity.made, fresh.identity.made);
    assert_eq!(foreign_job.identity.attempt, fresh.identity.attempt);
    assert!(!first.cancel_read(foreign_job), "foreign session is stale");
    assert!(
        first.take_read_job(reserve).is_none(),
        "foreign session did not clear the fresh request"
    );
    assert!(first.cancel_read(fresh));
    assert!(foreign.cancel_read(foreign_job));
}

#[test]
fn read_job_still_cancels_after_its_block_is_gone() {
    let reserve = Reserve {
        session: 10,
        generation: 11,
        id: 12,
    };
    let (mut store, recorded) = recorded_store(reserve);
    let job = store.take_read_job(reserve).expect("accepted record");
    assert_eq!(job.descriptor(), recorded.descriptor);
    store.evict_all();
    assert!(store.blocks.is_empty());
    assert!(store.cancel_read(job));
    assert!(!store.cancel_read(job));
    assert!(store.take_read_job(reserve).is_none());
}

#[test]
fn read_job_serves_all_fragments_of_the_record() {
    let (mut store, _) = fragment_stores();
    assert_eq!(store.blocks.len(), 2);
    let first = recorded_of(&store.blocks[0]).expect("first fragment");
    let second = recorded_of(&store.blocks[1]).expect("second fragment");
    assert_eq!(first, second);
    let job = store
        .take_read_job(first.reserve)
        .expect("the fragmented record is issued");
    assert_eq!(job.reserve(), first.reserve);
    assert_eq!(job.descriptor(), first.descriptor);
    assert!(store.take_read_job(first.reserve).is_none());
    assert!(store.cancel_read(job));
}

#[test]
fn read_job_refuses_pending_missing_and_wrong_records_without_side_effects() {
    let reserve = Reserve {
        session: 20,
        generation: 21,
        id: 22,
    };
    let (mut store, _) = recorded_store(reserve);
    let before = store.attempt;
    for wrong in [
        Reserve {
            session: 19,
            generation: 21,
            id: 22,
        },
        Reserve {
            session: 20,
            generation: 19,
            id: 22,
        },
        Reserve {
            session: 20,
            generation: 21,
            id: 23,
        },
    ] {
        assert!(store.take_read_job(wrong).is_none());
        assert_eq!(store.attempt, before, "a wrong key takes no attempt");
        assert!(store.read.is_none());
    }
    let job = store
        .take_read_job(reserve)
        .expect("the refusal left the cell free");
    assert!(store.cancel_read(job));

    let before = store.attempt;
    store.set_aside(256);
    assert!(store.take_read_job(reserve).is_none());
    assert_eq!(store.attempt, before, "a pending record takes no attempt");
    assert!(store.read.is_none());
    assert_eq!(store.close_frame(0), Closed::Unmatched);
    assert!(store.take_read_job(reserve).is_none());
    assert_eq!(store.attempt, before, "a missing record takes no attempt");
    assert!(store.read.is_none());

    let mut emulator = numbered_emulator(1300);
    pack_emulator(&mut emulator);
    assert!(
        emulator.take_read_job(reserve).is_none(),
        "an unrecorded packed block is not issued"
    );
    let (mut pending, _) = accepted_emulator(reserve);
    feed(&mut pending, b"\x1b[3J");
    assert!(pending.take_read_job(reserve).is_none());
}

#[test]
fn read_attempt_does_not_wrap_after_maximum() {
    let reserve = Reserve {
        session: 30,
        generation: 31,
        id: 32,
    };
    let (mut store, _) = recorded_store(reserve);
    store.attempt = u64::MAX - 1;
    let job = store.take_read_job(reserve).expect("one last attempt");
    assert_eq!(job.identity.attempt, u64::MAX);
    assert!(store.cancel_read(job));
    assert!(store.take_read_job(reserve).is_none());
    assert_eq!(store.attempt, u64::MAX);
    assert!(store.read.is_none());
}

#[test]
fn read_and_spill_cells_are_independent_and_share_the_attempt_counter() {
    let read_reserve = Reserve {
        session: 40,
        generation: 41,
        id: 42,
    };
    let spill_reserve = Reserve {
        session: 43,
        generation: 44,
        id: 45,
    };
    let (mut emulator, descriptor) = accepted_emulator(read_reserve);
    let read_job = emulator
        .take_read_job(read_reserve)
        .expect("accepted record");
    assert_eq!(read_job.descriptor(), descriptor);
    let spill_job = emulator
        .take_spill_job(spill_reserve, 512)
        .expect("the read leaves the spill cell free");
    assert_eq!(spill_job.reserve(), spill_reserve);
    assert_eq!(spill_job.base(), 256);
    assert_eq!(
        spill_job.identity.attempt,
        read_job.identity.attempt.checked_add(1).expect("attempt")
    );
    assert!(emulator.take_read_job(read_reserve).is_none());
    assert!(emulator.take_spill_job(spill_reserve, 512).is_none());

    assert!(emulator.cancel_read(read_job));
    let read_again = emulator
        .take_read_job(read_reserve)
        .expect("the read cell is free while spill stays occupied");
    assert_eq!(read_again.descriptor(), descriptor);
    assert_eq!(emulator.cancel_spill(spill_job), Finished::Cancelled);
    assert!(emulator.cancel_read(read_again));

    let spill_again = emulator
        .take_spill_job(spill_reserve, 512)
        .expect("the spill cell is free");
    assert_eq!(spill_again.reserve(), spill_reserve);
    let read_final = emulator
        .take_read_job(read_reserve)
        .expect("the read cell is free");
    assert_eq!(emulator.cancel_spill(spill_again), Finished::Cancelled);
    assert!(
        emulator.take_read_job(read_reserve).is_none(),
        "cancelling spill leaves the read cell occupied"
    );
    assert!(emulator.cancel_read(read_final));
}

#[test]
fn load_verifies_with_the_job_descriptor_and_rejects_corrupted_sections() {
    let reserve = Reserve {
        session: 90,
        generation: 91,
        id: 92,
    };
    let (mut emulator, sections) = accepted_sections(reserve);
    let job = emulator.take_read_job(reserve).expect("accepted record");
    let mut prefix = sections.prefix.clone();
    prefix[8] ^= 1;
    let crc = crc32fast::hash(&prefix[..44]);
    prefix[44..48].copy_from_slice(&crc.to_le_bytes());
    assert!(matches!(
        load(job, &prefix, &sections.geometry, &sections.body),
        Err(Error::WrongRecord)
    ));
    let mut geometry = sections.geometry.clone();
    geometry[0] ^= 1;
    assert!(matches!(
        load(job, &sections.prefix, &geometry, &sections.body),
        Err(Error::GeometryCrc)
    ));
    let mut body = sections.body.clone();
    *body.last_mut().expect("packed body") ^= 1;
    assert!(matches!(
        load(job, &sections.prefix, &sections.geometry, &body),
        Err(Error::BodyCrc)
    ));
    assert!(
        emulator.take_read_job(reserve).is_none(),
        "failed verification touches no cell"
    );
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the real record verifies");
    assert_eq!(done.job().reserve(), reserve);
    assert_eq!(done.job().descriptor(), sections.descriptor);
    assert_eq!(done.loaded().id(), sections.descriptor.id);
    assert_eq!(done.loaded().base(), sections.descriptor.base);
    assert!(!done.loaded().as_bytes().is_empty());
    assert!(emulator.cancel_read(job));
    let retry = emulator
        .take_read_job(reserve)
        .expect("the record is issued after a failed load and cancellation");
    let retry_done = load(retry, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the retry verifies");
    assert_eq!(emulator.finish_read(retry_done), Finished::Installed);
}

#[test]
fn finish_read_installs_a_verified_body_and_scan_reuses_it() {
    let reserve = Reserve {
        session: 100,
        generation: 101,
        id: 102,
    };
    let mut reference = numbered_emulator(1300);
    let expected = history(&mut reference);
    let (mut emulator, sections) = accepted_sections(reserve);
    let job = emulator.take_read_job(reserve).expect("accepted record");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the record verifies");
    assert_eq!(emulator.finish_read(done), Finished::Installed);
    let next = emulator
        .take_read_job(reserve)
        .expect("the completion frees the read cell");
    assert!(emulator.cancel_read(next));
    let before = unpack_count();
    let mut lines = Vec::new();
    emulator.scan(LineNo(0), Toward::Newer, |line, text| {
        lines.push((line.0, text.text().to_string()));
        if line.0 == 255 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    assert_eq!(
        unpack_count(),
        before,
        "scan reuses the installed body without unpacking"
    );
    let expected: Vec<_> = expected
        .into_iter()
        .filter(|(number, _)| *number < 256)
        .collect();
    assert_eq!(lines, expected);
}

/// The geometry of a record read alone frees the read cell, and is not taken
/// for its body: the next attempt, given at once, is another, and brings it.
#[test]
fn a_geometry_read_ends_its_attempt_and_leaves_the_body_to_the_next() {
    let reserve = Reserve {
        session: 105,
        generation: 106,
        id: 107,
    };
    let (mut emulator, sections) = accepted_sections(reserve);
    let made = emulator.store().blocks[0].made;
    let first = emulator.take_read_job(reserve).expect("accepted record");
    assert!(emulator.take_read_job(reserve).is_none(), "one at a time");
    let done =
        load_geometry(first, &sections.prefix, &sections.geometry).expect("the geometry verifies");
    assert_eq!(emulator.finish_geometry_status(done), ReadFinish::Installed);
    let cache = &emulator.store().cache;
    let shapes = cache
        .peek_shapes(made)
        .expect("the shapes are kept")
        .to_vec();
    assert_eq!(shapes.len(), usize::from(sections.descriptor.lines));
    assert!(cache.get(made).is_none(), "no body came with them");

    let next = emulator
        .take_read_job(reserve)
        .expect("the completion frees the read cell");
    assert_eq!(next.reserve(), reserve);
    assert_eq!(next.descriptor(), sections.descriptor);
    assert_eq!(next.identity.attempt, first.identity.attempt + 1);
    assert!(!emulator.cancel_read(first), "the first is over already");
    assert!(emulator.take_read_job(reserve).is_none(), "the next stands");

    let done = load(next, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the record verifies");
    assert_eq!(emulator.finish_read(done), Finished::Installed);
    let cache = &emulator.store().cache;
    assert!(cache.get(made).is_some(), "the body came with the next");
    assert_eq!(cache.peek_shapes(made), Some(&shapes[..]));
}

#[test]
fn finish_read_admits_the_verified_body_into_an_empty_cache_without_copy_or_unpack() {
    let reserve = Reserve {
        session: 110,
        generation: 111,
        id: 112,
    };
    let (mut store, sections) = accepted_store_sections(reserve);
    let made = store.blocks[0].made;
    let before = unpack_count();
    assert!(matches!(
        store.cache.peek(
            made,
            store.blocks[0].source().expect("the body is available")
        ),
        Unpacked::Owned(_)
    ));
    assert_eq!(
        unpack_count(),
        before + 1,
        "the cache is empty before installation"
    );
    let job = store.take_read_job(reserve).expect("accepted record");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the record verifies");
    let body_at = done.loaded().as_bytes().as_ptr();
    assert_eq!(store.finish_read(done), Finished::Installed);
    let before = unpack_count();
    {
        let cached = store.cache.peek(
            made,
            store.blocks[0].source().expect("the body is available"),
        );
        assert_eq!(unpack_count(), before, "the admitted body is reused");
        let Unpacked::Bytes(bytes) = cached else {
            panic!("the admitted body is cached");
        };
        assert_eq!(bytes.as_ptr(), body_at, "the body moved without a copy");
    }
    let before = unpack_count();
    let mut lines = Vec::new();
    let _ = store.scan(
        0,
        Toward::Newer,
        &mut |line: LineNo, text: &LineText<'_>| {
            lines.push((line.0, text.text().to_string()));
            ControlFlow::Continue(())
        },
    );
    assert_eq!(unpack_count(), before, "scan did not unpack again");
    let expected: Vec<(u64, String)> = (0..256)
        .map(|number| (number, format!("{number:04}")))
        .collect();
    assert_eq!(lines, expected);
    store
        .check()
        .expect("the store stays valid after installation");
}

#[test]
fn late_and_repeated_read_done_leave_a_new_attempt_in_place() {
    let reserve = Reserve {
        session: 120,
        generation: 121,
        id: 122,
    };
    let (mut emulator, sections) = accepted_sections(reserve);
    let first_job = emulator.take_read_job(reserve).expect("first attempt");
    let first_done = load(
        first_job,
        &sections.prefix,
        &sections.geometry,
        &sections.body,
    )
    .expect("first response verifies");
    assert!(emulator.cancel_read(first_job));
    let fresh_job = emulator
        .take_read_job(reserve)
        .expect("new attempt after cancellation");
    let fresh_done = load(
        fresh_job,
        &sections.prefix,
        &sections.geometry,
        &sections.body,
    )
    .expect("fresh response verifies");
    let late_done = load(
        first_job,
        &sections.prefix,
        &sections.geometry,
        &sections.body,
    )
    .expect("late copy still verifies its bytes");
    assert_eq!(emulator.finish_read(late_done), Finished::Stale);
    assert!(
        emulator.take_read_job(reserve).is_none(),
        "late response leaves the new attempt in place"
    );
    assert_eq!(emulator.finish_read(first_done), Finished::Stale);
    assert!(
        emulator.take_read_job(reserve).is_none(),
        "the old attempt stays stale after the new one"
    );
    assert_eq!(emulator.finish_read(fresh_done), Finished::Installed);

    let next_job = emulator
        .take_read_job(reserve)
        .expect("attempt after the installed read");
    let next_done = load(
        next_job,
        &sections.prefix,
        &sections.geometry,
        &sections.body,
    )
    .expect("next response verifies");
    let repeat = load(
        fresh_job,
        &sections.prefix,
        &sections.geometry,
        &sections.body,
    )
    .expect("duplicate completion verifies");
    assert_eq!(emulator.finish_read(repeat), Finished::Stale);
    assert!(
        emulator.take_read_job(reserve).is_none(),
        "a repeated completion leaves the active attempt in place"
    );
    assert_eq!(emulator.finish_read(next_done), Finished::Installed);
}

#[test]
fn late_read_done_does_not_install_or_clear_the_new_attempt() {
    let reserve = Reserve {
        session: 125,
        generation: 126,
        id: 127,
    };
    let (mut store, sections) = accepted_store_sections(reserve);
    let made = store.blocks[0].made;
    let old_job = store.take_read_job(reserve).expect("first attempt");
    let old_done = load(
        old_job,
        &sections.prefix,
        &sections.geometry,
        &sections.body,
    )
    .expect("first response verifies");
    assert!(store.cancel_read(old_job));
    let fresh_job = store
        .take_read_job(reserve)
        .expect("new attempt after cancellation");
    let fresh_done = load(
        fresh_job,
        &sections.prefix,
        &sections.geometry,
        &sections.body,
    )
    .expect("fresh response verifies");
    assert_eq!(store.finish_read(old_done), Finished::Stale);
    assert!(
        store.read.is_some(),
        "late response keeps the fresh attempt"
    );
    assert!(matches!(
        store.cache.peek(
            made,
            store.blocks[0].source().expect("the body is available")
        ),
        Unpacked::Owned(_)
    ));
    assert_eq!(store.finish_read(fresh_done), Finished::Installed);
    assert!(matches!(
        store.cache.peek(
            made,
            store.blocks[0].source().expect("the body is available")
        ),
        Unpacked::Bytes(_)
    ));
}

#[test]
fn finish_read_rejects_a_foreign_session_and_keeps_both_read_cells() {
    let first_reserve = Reserve {
        session: 130,
        generation: 131,
        id: 132,
    };
    let foreign_reserve = Reserve {
        session: 140,
        generation: 131,
        id: 132,
    };
    let (mut first, first_sections) = accepted_sections(first_reserve);
    let (mut foreign, foreign_sections) = accepted_sections(foreign_reserve);
    let first_job = first.take_read_job(first_reserve).expect("first attempt");
    let foreign_job = foreign
        .take_read_job(foreign_reserve)
        .expect("foreign attempt");
    let first_done = load(
        first_job,
        &first_sections.prefix,
        &first_sections.geometry,
        &first_sections.body,
    )
    .expect("first response verifies");
    let foreign_done = load(
        foreign_job,
        &foreign_sections.prefix,
        &foreign_sections.geometry,
        &foreign_sections.body,
    )
    .expect("foreign response verifies");
    assert_eq!(first.finish_read(foreign_done), Finished::Stale);
    assert!(
        first.take_read_job(first_reserve).is_none(),
        "foreign response keeps the first read cell"
    );
    assert!(
        foreign.take_read_job(foreign_reserve).is_none(),
        "foreign response keeps its own read cell"
    );
    assert_eq!(first.finish_read(first_done), Finished::Installed);
    assert!(foreign.cancel_read(foreign_job));
}

#[test]
fn finish_read_frees_its_cell_for_missing_and_pending_records_without_installing() {
    let reserve = Reserve {
        session: 150,
        generation: 151,
        id: 152,
    };
    let (mut missing, sections) = accepted_store_sections(reserve);
    let job = missing.take_read_job(reserve).expect("accepted record");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the record verifies");
    missing.evict_all();
    assert_eq!(missing.finish_read(done), Finished::Stale);
    assert!(
        missing.read.is_none(),
        "a vanished record still frees its own read cell"
    );
    assert!(missing.blocks.is_empty());

    let pending_reserve = Reserve {
        session: 153,
        generation: 154,
        id: 155,
    };
    let (mut pending, sections) = accepted_store_sections(pending_reserve);
    let job = pending
        .take_read_job(pending_reserve)
        .expect("accepted record");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the record verifies");
    pending.set_aside(256);
    assert_eq!(pending.finish_read(done), Finished::Stale);
    assert!(
        pending.read.is_none(),
        "a pending record still frees its cell"
    );
    let block = &pending
        .pending
        .as_ref()
        .expect("the history is pending")
        .blocks[0];
    assert!(matches!(
        pending
            .cache
            .peek(block.made, block.source().expect("the body is available")),
        Unpacked::Owned(_)
    ));
}

#[test]
fn finish_read_installs_for_a_remaining_fragment_of_the_shared_record() {
    let reserve = Reserve {
        session: 160,
        generation: 161,
        id: 162,
    };
    let (mut store, sections) = accepted_store_sections(reserve);
    let saved = recorded_of(&store.blocks[0]).expect("the block has its record");
    store.set_aside(256);
    for number in 10..=20 {
        let rows = if number == 15 {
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
            changed: vec![LineNo(15)],
        }
    );
    assert_eq!(store.blocks.len(), 3, "two fragments and one plain line");
    let job = store
        .take_read_job(reserve)
        .expect("the fragmented record is issued");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the original sections verify");
    let body_at = done.loaded().as_bytes().as_ptr();
    store.set_limit(5);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks.len(), 1, "only one record fragment remains");
    assert_eq!(recorded_of(&store.blocks[0]), Some(saved));
    let before = unpack_count();
    assert_eq!(store.finish_read(done), Finished::Installed);
    let cached = store.cache.peek(
        store.blocks[0].made,
        store.blocks[0].source().expect("the body is available"),
    );
    assert_eq!(unpack_count(), before);
    let Unpacked::Bytes(bytes) = cached else {
        panic!("the admitted body is cached");
    };
    assert_eq!(bytes.as_ptr(), body_at);
    let before = unpack_count();
    let mut lines = Vec::new();
    let _ = store.scan(
        16,
        Toward::Newer,
        &mut |line: LineNo, text: &LineText<'_>| {
            lines.push((line.0, text.text().to_string()));
            ControlFlow::Continue(())
        },
    );
    assert_eq!(unpack_count(), before);
    let expected: Vec<(u64, String)> = (16..=20)
        .map(|number| (number, format!("{number:04}")))
        .collect();
    assert_eq!(lines, expected);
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
