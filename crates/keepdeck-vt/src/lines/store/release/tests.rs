use std::ops::ControlFlow;
use std::sync::Arc;

use crate::lines::block::tests::{index_owners, packed_owner, recorded_of};
use crate::lines::pack::unpack_count;
use crate::lines::store::tests::{
    close_reprint, line_texts, row_of, scanned, scanned_toward, SPILL,
};
use crate::lines::store::{ScanStop, WindowAction, WindowOutcome};
use crate::lines::tests::{pack_all, printed, styled_store, texts};
use crate::lines::{Closed, LineNo, LineStore, Need, Toward, WindowLineRef};
use crate::record::{load, prepare_spill};
use crate::{Cell, Finished, Reserve, Row};

pub(in crate::lines::store) fn simple_row(number: u64, cells: usize) -> Row {
    assert!(cells >= 4, "the number takes four cells");
    let text = format!("{number:04}{}", "x".repeat(cells - 4));
    let cells = text
        .chars()
        .map(|c| Cell::default().holding(std::iter::once(c)))
        .collect();
    Row::of(cells, false)
}

fn cells_for(number: u64) -> usize {
    if number < 16 {
        4 + usize::try_from(number % 2).expect("small remainder")
    } else {
        4 + usize::try_from(number % 4).expect("small remainder")
    }
}

pub(in crate::lines::store) struct Sections {
    pub(in crate::lines::store) prefix: Vec<u8>,
    pub(in crate::lines::store) geometry: Vec<u8>,
    pub(in crate::lines::store) body: Vec<u8>,
}

impl Sections {
    fn of(prepared: &crate::record::PreparedSpill<'_>) -> Self {
        let parts = prepared.parts();
        Self {
            prefix: parts.prefix().to_vec(),
            geometry: parts.geometry().to_vec(),
            body: parts.body().to_vec(),
        }
    }
}

pub(in crate::lines::store) fn accept_record(store: &mut LineStore, reserve: Reserve) -> Sections {
    let job = store
        .take_spill_job(reserve, 0)
        .expect("a packed block to spill");
    let prepared = prepare_spill(&job).expect("the spill prepares");
    let sections = Sections::of(&prepared);
    let receipt = prepared.confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);
    sections
}

pub(in crate::lines::store) fn accepted_store_sections(
    width: usize,
    mut line: impl FnMut(u64) -> (Vec<Row>, Option<u32>),
    reserve: Reserve,
) -> (LineStore, Sections) {
    let mut store = LineStore::new(usize::MAX, width);
    for number in 0..256 {
        let (rows, arrival) = line(number);
        store.push(&rows, number, arrival);
    }
    pack_all(&mut store);
    let sections = accept_record(&mut store, reserve);
    (store, sections)
}

fn store_of_rows(width: usize, line: impl FnMut(u64) -> (Vec<Row>, Option<u32>)) -> LineStore {
    accepted_store_sections(width, line, SPILL).0
}

/// Record `reserve` let go of as the window lets go of it, no row protected.
pub(in crate::lines::store) fn let_go(store: &mut LineStore, reserve: Reserve) -> WindowOutcome {
    let_go_past(store, reserve, 0)
}

/// The same with the newest `rows` rows protected.
fn let_go_past(store: &mut LineStore, reserve: Reserve, rows: usize) -> WindowOutcome {
    let tail = store
        .protected_tail(store.width(), rows)
        .expect("the rows are counted");
    store.apply_window(WindowAction::Release { reserve }, rows, tail)
}

/// Blocks `blocks` of `store` keep their record's body and their lines' forms.
fn assert_kept(store: &LineStore, blocks: &[usize]) {
    for &at in blocks {
        let block = &store.blocks[at];
        assert!(!block.body_released(), "block {at} keeps its body");
        assert_eq!(block.simple_max_cells(), None, "and its lines' forms");
    }
}

/// Blocks `blocks` of `store` let go of both, their lines `max_cells` at most.
fn assert_gone(store: &LineStore, blocks: &[usize], max_cells: u32) {
    for &at in blocks {
        let block = &store.blocks[at];
        assert!(block.body_released(), "block {at} let go of its body");
        assert_eq!(block.simple_max_cells(), Some(max_cells), "block {at}");
    }
}

fn simple_accepted() -> LineStore {
    store_of_rows(8, |number| {
        (
            vec![simple_row(
                number,
                4 + usize::try_from(number % 4).expect("small remainder"),
            )],
            Some(1),
        )
    })
}

fn split_store() -> LineStore {
    let mut store = store_of_rows(8, |number| {
        (vec![simple_row(number, cells_for(number))], Some(1))
    });
    store.set_aside(256);
    for number in 10..=20 {
        let rows = if number == 15 {
            vec![row_of(999)]
        } else {
            vec![simple_row(number, cells_for(number))]
        };
        store.push(&rows, 256 + number, Some(1));
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: 256,
            changed: vec![LineNo(15)],
        }
    );
    assert_eq!(store.blocks.len(), 3, "two fragments and one plain line");
    store
}

/// Cuts held lines through `through` from the front as the window policy
/// does, nothing protected.
fn cut_front(store: &mut LineStore, action: fn(LineNo) -> WindowAction, through: u64) {
    let tail = store
        .protected_tail(store.width(), 0)
        .expect("no row is protected");
    let outcome = store.apply_window(action(LineNo(through)), 0, tail);
    assert!(
        matches!(outcome, WindowOutcome::Applied | WindowOutcome::AppliedNeed(_)),
        "the cut through {through} is applied: {outcome:?}"
    );
}

/// A written body named by its oldest held line is released in every
/// fragment of its record at once, though its first fragment's start left
/// and another block stands between them; that block keeps its own. A line
/// held by a block of no record, or of another, or by none, names nothing,
/// and nothing changes.
#[test]
fn a_body_released_by_its_first_line_goes_from_every_fragment_and_no_other_block() {
    let mut store = split_store();
    let (record, between) = (store.blocks[0].made, store.blocks[1].made);
    let first = |store: &LineStore, at: usize| {
        let block = &store.blocks[at];
        LineNo(block.number(block.front))
    };
    let oldest = first(&store, 0).0;
    cut_front(&mut store, |through| WindowAction::Evict { through }, oldest);
    assert_eq!(store.blocks.len(), 3, "the first fragment keeps a line");
    assert!(store.blocks[0].front > 0, "its start left");
    let other = |store: &LineStore| {
        let block = &store.blocks[1];
        (
            packed_owner(block).map(Arc::as_ptr),
            block.closed_body().map(|body| body.as_ptr()),
            recorded_of(block).is_none(),
        )
    };
    let before = other(&store);
    let tail = store
        .protected_tail(store.width(), 0)
        .expect("no row is protected");
    let high = LineNo(store.high() + 5);
    for (made, line) in [
        (between, first(&store, 1)),
        (record, first(&store, 1)),
        (between, first(&store, 2)),
        (record, high),
    ] {
        assert_eq!(
            store.apply_window(WindowAction::ReleaseBody { made, first: line }, 0, tail),
            WindowOutcome::Stale,
            "body {made} by line {line:?}"
        );
        assert!(!store.blocks[0].body_released() && !store.blocks[2].body_released());
    }

    let line = first(&store, 0);
    assert_eq!(
        store.apply_window(WindowAction::ReleaseBody { made: record, first: line }, 0, tail),
        WindowOutcome::Applied
    );
    assert!(store.blocks[0].body_released(), "the first fragment let go");
    assert!(store.blocks[2].body_released(), "and the last");
    assert_eq!(other(&store), before, "the block between keeps its own");
    store.check().expect("the released store is valid");
}

/// A spill's receipt is recorded on its block found by the job's base and
/// whole length, though the block's start left while the spill was out and
/// other blocks stand after it; one for a block gone is stale.
#[test]
fn a_receipt_finds_its_block_by_number_after_its_start_left() {
    let mut store = LineStore::new(usize::MAX, 8);
    for number in 0..600 {
        store.push(&[simple_row(number, 8)], number, Some(1));
    }
    pack_all(&mut store);
    let made = store.blocks[0].made;
    let job = store.take_spill_job(SPILL, 0).expect("the oldest block spills");
    assert_eq!(job.made(), made);
    cut_front(&mut store, |through| WindowAction::Evict { through }, 3);
    assert_eq!(store.blocks[0].made, made, "the block keeps its other lines");
    assert_eq!(store.blocks[0].front, 4, "its start left");
    let receipt = prepare_spill(&job).expect("the spill prepares").confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    assert!(recorded_of(&store.blocks[0]).is_some(), "the block is recorded");
    assert!(recorded_of(&store.blocks[1]).is_none(), "no other is");
    store.check().expect("the recorded store is valid");

    let reserve = Reserve {
        id: SPILL.id + 1,
        ..SPILL
    };
    let job = store.take_spill_job(reserve, 0).expect("the next block spills");
    let next = job.made();
    let through = store.blocks[1].end_number() - 1;
    assert_eq!(store.blocks[1].made, next);
    cut_front(&mut store, |through| WindowAction::Evict { through }, through);
    assert!(store.blocks.iter().all(|block| block.made != next), "its block left");
    let receipt = prepare_spill(&job).expect("the spill prepares").confirm();
    assert_eq!(store.finish_spill(receipt), Finished::Stale);
    assert!(store.spill.is_none(), "the stale receipt frees the cell");
    assert!(store.blocks.iter().all(|block| recorded_of(block).is_none()));
    store.check().expect("the store is valid");
}

/// A record's fragments with a block between them are one record in the
/// held records and one body in the window facts, both in the order of its
/// first fragment, and the block between is its own.
#[test]
fn a_record_s_fragments_around_another_block_are_one_record_and_one_body() {
    let store = split_store();
    let (record, between) = (store.blocks[0].made, store.blocks[1].made);
    let lines = |at: usize| {
        let block = &store.blocks[at];
        WindowLineRef {
            first: LineNo(block.number(block.front)),
            last: LineNo(block.end_number() - 1),
        }
    };
    let held = store.held_records();
    let records: Vec<(LineNo, LineNo)> = held
        .records
        .iter()
        .map(|record| (record.first, record.last))
        .collect();
    assert_eq!(records, [(lines(0).first, lines(2).last)], "one record");
    assert_eq!(held.first_unrecorded, Some(lines(1).first));

    let facts = store.window_facts(0);
    let bodies: Vec<(u64, Vec<WindowLineRef>)> = facts
        .bodies
        .iter()
        .map(|body| (body.id, body.refs.clone()))
        .collect();
    let mut expected = vec![(record, vec![lines(0), lines(2)])];
    let plain = &store.blocks[1];
    if plain.packed_body().is_some() || plain.closed_body().is_some() {
        expected.push((between, vec![lines(1)]));
    }
    assert_eq!(bodies, expected, "the record's body first, the block between apart");
}

#[test]
fn a_record_s_lines_stay_in_its_bounds_with_other_blocks_between_its_fragments() {
    let mut store = split_store();
    let record = store.blocks[0].made;
    let between = store.blocks[1].made;
    let mades: Vec<u64> = store.blocks.iter().map(|block| block.made).collect();
    assert_eq!(mades, [record, between, record], "a plain line between two fragments");
    assert!(recorded_of(&store.blocks[1]).is_none());
    let (base, lines) = (store.blocks[0].base, store.blocks[0].len() as u64);
    let plain = &store.blocks[1];
    assert!(
        base <= plain.number(plain.front) && plain.end_number() <= base + lines,
        "the line between is numbered inside the record"
    );
    store.check().expect("the split store is valid");

    // Reprinted again, line 12 changed: a third fragment, and a new block
    // between two of them besides the old one.
    let end = store.high();
    store.set_aside(end);
    for (at, number) in (10..=20).enumerate() {
        let row = match number {
            12 => row_of(998),
            15 => row_of(999),
            _ => simple_row(number, cells_for(number)),
        };
        store.push(&[row], end + at as u64, Some(1));
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: end,
            changed: vec![LineNo(12)],
        }
    );
    assert_eq!(
        store
            .blocks
            .iter()
            .filter(|block| block.made == record)
            .count(),
        3,
        "three fragments of one record"
    );
    assert_eq!(
        store.record_blocks(record, base, lines as usize).count(),
        3,
        "found by number past the blocks between"
    );
    store.check().expect("a second reprint leaves a valid store");

    for width in [4, 2, 8] {
        store.set_width(width).expect("the body is available");
        store.check().expect("the resized store is valid");
    }
    // Lines 10 and 11 are the whole first fragment: a trim through 11 takes
    // it all.
    cut_front(&mut store, |through| WindowAction::Trim { through }, 11);
    assert_eq!(store.first(), Some(12));
    store.check().expect("a trim of the first fragment leaves a valid store");
    cut_front(&mut store, |through| WindowAction::Evict { through }, 15);
    assert_eq!(store.first(), Some(16));
    store.check().expect("an eviction past the lines between leaves a valid store");
    // Two lines of one row each fit the limit: 19 and 20.
    store.set_limit(2);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.first(), Some(19));
    store.check().expect("the limit's cut leaves a valid store");
    store.evict_all();
    store.check().expect("the cleared store is valid");
    assert_eq!(store.lines(), 0);
}

#[test]
fn a_reprint_across_two_records_keeps_each_line_in_its_own() {
    let (mut store, _) = accepted_store_sections(
        8,
        |number| (vec![simple_row(number, cells_for(number))], Some(1)),
        SPILL,
    );
    for number in 256..=512 {
        store.push(&[simple_row(number, cells_for(number))], number, Some(1));
    }
    pack_all(&mut store);
    accept_record(&mut store, Reserve { id: SPILL.id + 1, ..SPILL });
    let (first, second) = (store.blocks[0].made, store.blocks[1].made);
    assert!(recorded_of(&store.blocks[1]).is_some(), "the second record");

    // The last line of the first record and the first of the second
    // changed: one new block holds both, across the records' border.
    let end = store.high();
    store.set_aside(end);
    for (at, number) in (250..=262).enumerate() {
        let row = match number {
            255 | 256 => row_of(900 + number),
            _ => simple_row(number, cells_for(number)),
        };
        store.push(&[row], end + at as u64, Some(1));
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: end,
            changed: vec![LineNo(255), LineNo(256)],
        }
    );
    store.check().expect("a reprint across two records leaves a valid store");
    let mades: Vec<u64> = store.blocks.iter().map(|block| block.made).collect();
    assert_eq!(mades.len(), 3);
    assert_eq!((mades[0], mades[2]), (first, second));
    let across = &store.blocks[1];
    assert!(![first, second].contains(&across.made));
    assert_eq!(
        (across.number(across.front), across.end_number()),
        (255, 257)
    );
    // Each block is found by number, the one across the border too, and
    // the records held from each block on begin where the whole pass says.
    for at in 0..3 {
        let block = &store.blocks[at];
        let found: Vec<usize> = store
            .record_blocks(block.made, block.base, block.len())
            .collect();
        assert_eq!(found, [at], "block {at}");
        assert_eq!(
            store.record_fragment_start(at),
            store.record_fragment_start_whole(at),
            "from block {at}"
        );
    }
}

/// What [`LineStore::check`] says of blocks whose lines run past the end, and
/// of two that share a serial: with no record, and with another's.
#[test]
fn check_finds_lines_past_the_end_and_a_serial_two_blocks_share() {
    let mut record = split_store();
    let len = record.blocks[2].len();
    record.blocks[2].end = len + 1;

    let mut numbers = styled_store(3);
    let base = u64::MAX - 1;
    numbers.blocks[0].base = base;

    let mut plain = styled_store(crate::lines::block::BLOCK_LINES as u64 + 10);
    assert_eq!(plain.blocks.len(), 2);
    let plain_made = plain.blocks[0].made;
    plain.blocks[1].made = plain_made;

    let mut fragment = split_store();
    let made = fragment.blocks[0].made;
    fragment.blocks[1].made = made;

    let cases = [
        ("a record", record, format!("block 2 holds 16..{} of {len}", len + 1)),
        ("the numbers", numbers, format!("block 0 lines from {base} pass the last number")),
        ("two plain", plain, format!("block 0 made {plain_made} is shared without a record")),
        ("a fragment", fragment, format!("block 15 made {made} does not share the recorded index")),
    ];
    for (what, store, error) in cases {
        assert_eq!(store.check(), Err(error), "{what}");
    }
}

#[test]
fn a_whole_simple_record_lets_go_of_its_body_and_forms_and_keeps_its_max_cells() {
    let mut store = simple_accepted();
    let owners = index_owners(&store.blocks[0]);
    let unpacked = unpack_count();
    assert_kept(&store, &[0]);
    assert_eq!(let_go(&mut store, SPILL), WindowOutcome::Applied);
    assert_gone(&store, &[0], 7);
    assert_eq!(index_owners(&store.blocks[0]), owners);
    assert_eq!(unpack_count(), unpacked);
    assert!(store.read.is_none());
    store.check().expect("the store is valid");
}

#[test]
fn two_fragments_are_let_go_together_with_the_max_cells_of_both() {
    let mut store = split_store();
    assert_eq!(store.blocks[0].made, store.blocks[2].made);
    let widest = |at: usize| {
        let block = &store.blocks[at];
        let cells = (block.front..block.end).map(|index| block.shape(index).cells());
        cells.max().expect("a held line")
    };
    assert_eq!((widest(0), widest(2)), (5, 7));
    let owners = index_owners(&store.blocks[0]);
    let unpacked = unpack_count();
    assert_kept(&store, &[0, 2]);
    assert_eq!(let_go(&mut store, SPILL), WindowOutcome::Applied);
    assert_gone(&store, &[0, 2], 7);
    assert_eq!(index_owners(&store.blocks[0]), owners);
    assert_eq!(index_owners(&store.blocks[2]), owners);
    assert_eq!(unpack_count(), unpacked);
}

#[test]
fn a_window_over_one_fragment_keeps_the_whole_record_until_it_goes() {
    let mut store = split_store();
    assert_eq!(
        store.rows_at(8).expect("the body is available"),
        11,
        "five, one plain and five rows"
    );
    store.show(1, 8, 6..7).expect("the body is available");
    assert_eq!(let_go(&mut store, SPILL), WindowOutcome::Deferred);
    assert_kept(&store, &[0, 2]);
    store.forget_view(1);
    assert_eq!(let_go(&mut store, SPILL), WindowOutcome::Applied);
    assert_gone(&store, &[0, 2], 7);
}

#[test]
fn a_protected_tail_counts_held_rows_across_number_gaps() {
    let stored = || {
        let mut store = store_of_rows(8, |number| {
            (vec![simple_row(number, cells_for(number))], Some(1))
        });
        let numbers: Vec<u64> = (10..=20).chain(30..=40).collect();
        close_reprint(&mut store, &numbers, &mut |number| {
            (vec![simple_row(number, cells_for(number))], 1)
        });
        assert_eq!(store.blocks.len(), 2);
        assert_eq!(store.lines(), 22);
        store.push(&[simple_row(100, 8)], 100, Some(1));
        assert_eq!(store.rows_at(8), Ok(23), "a row a line");
        store
    };
    for rows in [0, 1] {
        let mut store = stored();
        let outcome = let_go_past(&mut store, SPILL, rows);
        assert_eq!(outcome, WindowOutcome::Applied, "{rows} rows");
        assert_gone(&store, &[0, 1], 7);
    }
    for rows in [2, 12, 23] {
        let mut store = stored();
        let outcome = let_go_past(&mut store, SPILL, rows);
        assert_eq!(outcome, WindowOutcome::Stale, "{rows} rows");
        assert_kept(&store, &[0, 1]);
    }
}

#[test]
fn another_generation_does_not_match_the_record() {
    let mut store = simple_accepted();
    let foreign = Reserve {
        generation: SPILL.generation + 1,
        ..SPILL
    };
    assert_eq!(let_go(&mut store, foreign), WindowOutcome::Stale);
    assert_kept(&store, &[0]);
    assert_eq!(let_go(&mut store, SPILL), WindowOutcome::Applied);
}

#[test]
fn an_active_read_keeps_the_record_until_it_is_cancelled() {
    let mut store = simple_accepted();
    let owners = index_owners(&store.blocks[0]);
    let packed = Arc::strong_count(packed_owner(&store.blocks[0]).expect("packed body"));
    let unpacked = unpack_count();
    let job = store
        .take_read_job(SPILL)
        .expect("the record issues a read");
    assert_eq!(let_go(&mut store, SPILL), WindowOutcome::Deferred);
    assert_kept(&store, &[0]);
    assert!(store.read.is_some(), "the read cell stays");
    assert!(store.take_read_job(SPILL).is_none());
    assert_eq!(index_owners(&store.blocks[0]), owners);
    assert_eq!(
        Arc::strong_count(packed_owner(&store.blocks[0]).expect("packed body")),
        packed
    );
    assert_eq!(unpack_count(), unpacked);
    assert!(store.cancel_read(job));
    assert!(store.read.is_none());
    assert_eq!(let_go(&mut store, SPILL), WindowOutcome::Applied);
    assert_gone(&store, &[0], 7);
    assert_eq!(index_owners(&store.blocks[0]), owners);
}

#[test]
fn complex_lines_let_go_of_the_body_and_keep_their_forms_and_rows() {
    let arrival = store_of_rows(8, |number| {
        (vec![row_of(number)], Some(if number == 7 { 2 } else { 1 }))
    });
    let unit = store_of_rows(8, |number| {
        let rows = if number == 7 {
            printed("中".as_bytes(), 8, 8)
        } else {
            vec![row_of(number)]
        };
        (rows, Some(1))
    });
    let rows = store_of_rows(4, |number| {
        let rows = if number == 7 {
            printed(b"abcdefgh", 4, 20)
        } else {
            vec![row_of(number)]
        };
        (rows, Some(1))
    });
    let lines = |store: &LineStore| {
        let block = &store.blocks[0];
        let line = |index| (block.shape(index), block.rows(index));
        (block.front..block.end).map(line).collect::<Vec<_>>()
    };
    for (what, mut store) in [("arrival", arrival), ("unit", unit), ("rows", rows)] {
        let before = lines(&store);
        assert_eq!(let_go(&mut store, SPILL), WindowOutcome::Applied, "{what}");
        let block = &store.blocks[0];
        assert!(block.body_released(), "{what}");
        assert_eq!(block.simple_max_cells(), None, "{what}");
        assert_eq!(lines(&store), before, "{what}");
        store.check().expect("the store is valid");
    }
}

#[test]
fn release_body_drops_packed_until_a_verified_read_restores_it() {
    let reserve = Reserve {
        session: 196,
        generation: 197,
        id: 198,
    };
    let (mut store, sections) = accepted_store_sections(
        8,
        |number| (vec![simple_row(number, cells_for(number))], Some(1)),
        reserve,
    );
    let made = store.blocks[0].made;
    let expected_scan = scanned(&mut store);
    let expected_rows = line_texts(&store, 8);
    let weak = Arc::downgrade(packed_owner(&store.blocks[0]).expect("packed owner"));
    assert!(weak.upgrade().is_some());

    assert_eq!(let_go(&mut store, reserve), WindowOutcome::Applied);
    assert_gone(&store, &[0], 7);
    assert!(
        weak.upgrade().is_none(),
        "the original Packed has no strong owner"
    );
    assert!(
        store.cache.get(made).is_none(),
        "the cache has no source body"
    );

    let mut called = 0;
    let flow = store.scan(0, Toward::Newer, &mut |_, _| {
        called += 1;
        ControlFlow::Continue(())
    });
    assert_eq!(
        flow,
        ControlFlow::Break(ScanStop::Need {
            need: Need::full(reserve),
            from: LineNo(0),
            toward: Toward::Newer,
        })
    );
    assert_eq!(called, 0, "the visitor sees no line from a missing body");

    let mut rows = Vec::new();
    let mut starts = Vec::new();
    let mut walk = store.rows_from(0, 8).expect("the body is available");
    assert_eq!(
        walk.next_line(&mut rows, &mut starts),
        Err(Need::full(reserve))
    );
    assert!(rows.is_empty() && starts.is_empty());
    assert_eq!(
        walk.next_line(&mut rows, &mut starts),
        Err(Need::full(reserve))
    );
    assert!(
        rows.is_empty() && starts.is_empty(),
        "the walk did not advance on a miss"
    );

    let job = store
        .take_read_job(reserve)
        .expect("released record read job");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the original sections verify");
    let before_unpack = unpack_count();
    assert_eq!(store.finish_read(done), Finished::Installed);
    assert_eq!(scanned(&mut store), expected_scan);
    assert_eq!(line_texts(&store, 8), expected_rows);
    assert_eq!(unpack_count(), before_unpack, "the verified body is reused");

    store.cache.forget(made);
    let flow = store.scan(0, Toward::Newer, &mut |_, _| ControlFlow::Continue(()));
    assert_eq!(
        flow,
        ControlFlow::Break(ScanStop::Need {
            need: Need::full(reserve),
            from: LineNo(0),
            toward: Toward::Newer,
        })
    );
    let mut walk = store.rows_from(0, 8).expect("the body is available");
    assert_eq!(
        walk.next_line(&mut Vec::new(), &mut Vec::new()),
        Err(Need::full(reserve))
    );
}

#[test]
fn release_body_drops_every_fragment_owner_and_keeps_the_shared_index() {
    let mut store = split_store();
    let made = store.blocks[0].made;
    assert_eq!(store.blocks[2].made, made);
    assert_eq!(index_owners(&store.blocks[0]), Some(2));
    let first = Arc::downgrade(packed_owner(&store.blocks[0]).expect("first fragment owner"));
    let second = Arc::downgrade(packed_owner(&store.blocks[2]).expect("second fragment owner"));

    assert_eq!(let_go(&mut store, SPILL), WindowOutcome::Applied);
    assert!(
        first.upgrade().is_none(),
        "the first fragment dropped its owner"
    );
    assert!(
        second.upgrade().is_none(),
        "the second fragment dropped its owner"
    );
    assert!(store.cache.get(made).is_none());
    assert_eq!(index_owners(&store.blocks[0]), Some(2));
    store.check().expect("the store stays valid");
}

#[test]
fn a_released_missing_body_does_not_pull_cut_or_transfer() {
    let reserve = Reserve {
        session: 202,
        generation: 203,
        id: 204,
    };
    let (mut store, _) = accepted_store_sections(
        8,
        |number| (vec![simple_row(number, cells_for(number))], Some(1)),
        reserve,
    );
    let made = store.blocks[0].made;
    assert_eq!(let_go(&mut store, reserve), WindowOutcome::Applied);
    let lines = store.lines();
    let rows = store.rows_at(8).expect("the body is available");
    let high = store.high();

    assert!(store.pull().is_none());
    assert!(store.split_last(1).is_none());
    assert_eq!(store.lines(), lines);
    assert_eq!(store.rows_at(8).expect("the body is available"), rows);
    assert_eq!(store.high(), high);

    let mut dest = LineStore::new(usize::MAX, 8);
    assert!(!dest.push_stored(&store.blocks[0], 0, 42, 8));
    assert_eq!(dest.lines(), 0);
    assert_eq!(dest.rows_at(8).expect("the body is available"), 0);
    assert!(store.cache.get(made).is_none());
    store.check().expect("the store stays valid");
}

#[test]
fn a_restored_body_split_seals_before_the_cache_leaves() {
    let reserve = Reserve {
        session: 205,
        generation: 206,
        id: 207,
    };
    let (mut store, sections) = accepted_store_sections(
        8,
        |number| (vec![simple_row(number, cells_for(number))], Some(1)),
        reserve,
    );
    let made = store.blocks[0].made;
    let full_rows = store.rows_at(4).expect("the forms are held");
    let full_arrival = store.arrival();
    let full_lines = store.lines();
    assert_eq!(let_go(&mut store, reserve), WindowOutcome::Applied);
    // Its lines' forms went with the body, and at 4 columns they tell its rows.
    let need = Need::geometry(reserve);
    assert_eq!(store.set_width(4), Err(need));
    assert_eq!(store.rows_at(4), Err(need));

    let job = store
        .take_read_job(reserve)
        .expect("released record read job");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the original sections verify");
    assert_eq!(store.finish_read(done), Finished::Installed);
    assert_eq!(store.rows_at(4), Ok(full_rows), "laid out by the read");
    assert_eq!((store.arrival(), store.lines()), (full_arrival, full_lines));

    let tail = store.split_last(1).expect("the last row splits");
    assert_eq!((tail.number, tail.arrival), (256, None));
    assert_eq!(texts(&tail.rows), ["xxx"], "the issued tail");
    store.cache.forget(made);
    store.push(&printed(b"next", 4, 20), 257, Some(1));

    assert!(
        store.cache.get(made).is_none(),
        "the split no longer needs the forgotten body"
    );
    assert_eq!(
        store.lines(),
        full_lines + 1,
        "the push after the split keeps the new line"
    );
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        full_rows,
        "rows after tail and push"
    );
    assert_eq!(
        store.arrival(),
        full_arrival + 1,
        "arrival after tail and push"
    );
    assert_eq!(store.high(), 258);
    assert_eq!(store.first(), Some(0));
    assert_eq!(
        scanned_toward(&mut store, 255, Toward::Newer),
        [(255, "0255".to_string()), (257, "next".to_string())],
        "the held prefix and the new line keep their text and numbers"
    );
    store
        .check()
        .expect("the split and push leave a valid store");
}

#[test]
fn a_refused_release_keeps_the_packed_owner() {
    let reserve = Reserve {
        session: 199,
        generation: 200,
        id: 201,
    };
    let (mut store, _) = accepted_store_sections(
        8,
        |number| (vec![simple_row(number, cells_for(number))], Some(1)),
        reserve,
    );
    let made = store.blocks[0].made;
    let expected = scanned(&mut store);
    let body = store
        .cache
        .get(made)
        .expect("the scan cached the body")
        .as_ptr();
    let weak = Arc::downgrade(packed_owner(&store.blocks[0]).expect("packed owner"));
    let job = store.take_read_job(reserve).expect("an active read");

    assert_eq!(let_go(&mut store, reserve), WindowOutcome::Deferred);
    assert_kept(&store, &[0]);
    assert!(
        weak.upgrade().is_some(),
        "the refusal keeps the packed owner"
    );
    assert_eq!(
        store.cache.get(made).map(|body| body.as_ptr()),
        Some(body),
        "the refusal keeps the cache entry"
    );
    assert!(store.cancel_read(job));
    assert_eq!(scanned(&mut store), expected);
    assert_eq!(let_go(&mut store, reserve), WindowOutcome::Applied);
    assert!(weak.upgrade().is_none());
}
