use super::release::protected_geometry_tests::{pair_store, shaped_pair_store};
use super::release::tests::{accept_record, accepted_store_sections, let_go, simple_row, Sections};
use super::scan_protected_tests::install;
use super::tests::{assert_same_rows_from, line_texts};
use super::{HeightStep, LineStore, ProtectedTail, WindowOutcome};
use crate::lines::tests::{pack_all, printed};
use crate::lines::Need;
use crate::record::{load, load_geometry};
use crate::{Finished, LineNo, ReadFinish, Reserve};

const A: Reserve = Reserve {
    session: 241,
    generation: 242,
    id: 243,
};
const B: Reserve = Reserve {
    session: 241,
    generation: 242,
    id: 244,
};

fn simple_line(number: u64) -> (Vec<crate::Row>, Option<u32>) {
    (vec![crate::lines::store::tests::row_of(number)], Some(1))
}

#[test]
fn show_keeps_its_old_window_for_a_need_and_replaces_it_after_a_read() {
    let (mut store, sections_a, sections_b) = pair_store(A, B);
    let made_b = store.blocks[1].made;
    store.show(1, 8, 0..2).expect("the old window");
    assert_eq!(
        let_go(&mut store, A),
        WindowOutcome::Deferred,
        "the old window shows A"
    );
    assert!(!store.blocks[0].body_released(), "A keeps its body");
    assert_eq!(let_go(&mut store, B), WindowOutcome::Applied);
    assert!(store.cache.get(made_b).is_none());

    assert_eq!(
        store.show(1, 8, 256..258),
        Err(Need::full(B)),
        "showing the released B needs B's body"
    );
    assert_eq!(
        let_go(&mut store, A),
        WindowOutcome::Deferred,
        "the failed show keeps the old window on A"
    );
    assert!(!store.blocks[0].body_released(), "A keeps its body");

    install(&mut store, B, &sections_b);
    store.show(1, 8, 256..258).expect("the new window");
    assert_eq!(
        let_go(&mut store, A),
        WindowOutcome::Applied,
        "the old window on A is replaced"
    );
    assert_eq!(
        let_go(&mut store, B),
        WindowOutcome::Deferred,
        "the new window shows B"
    );
    assert!(
        store.cache.resident(made_b).is_some(),
        "B keeps what was read"
    );

    store.show(1, 8, 10..10).expect("an empty range");
    assert_eq!(
        let_go(&mut store, B),
        WindowOutcome::Applied,
        "an empty range removes the view's window"
    );
    store.check().expect("the store stays valid");
    drop(sections_a);
}

#[test]
fn count_indices_and_rows_match_the_reference_on_another_width() {
    let (mut store, sections_a, sections_b) = pair_store(A, B);
    assert_eq!(let_go(&mut store, A), WindowOutcome::Applied);
    assert_eq!(let_go(&mut store, B), WindowOutcome::Applied);
    install(&mut store, A, &sections_a);
    install(&mut store, B, &sections_b);

    let mut reference = shaped_pair_store();
    let width = 4;
    reference.set_width(width).expect("the body is available");
    store.count(width).expect("the first exact count");
    assert!(store
        .blocks
        .iter()
        .all(|block| block.counted(width).is_some()));
    store.count(width).expect("the repeated exact count");
    assert_eq!(
        store.rows_at(width).expect("the rows at width"),
        reference
            .rows_at(width)
            .expect("the reference rows at width")
    );
    for line in [0, 1, 17, 255, 256, 300, 511] {
        for sub in [0, 1, 7] {
            assert_eq!(
                store.index_of(line, sub, width).expect("the index"),
                reference
                    .index_of(line, sub, width)
                    .expect("the reference index"),
                "index of line {line} row {sub} at width {width}"
            );
        }
    }
    assert_same_rows_from(&store, &reference, width);
    assert_eq!(line_texts(&store, width), line_texts(&reference, width));
    store.check().expect("the counted store stays valid");
}

#[test]
fn exact_reads_surface_a_missing_unit_body_and_do_not_record_a_count() {
    let reserve = Reserve {
        session: 251,
        generation: 252,
        id: 253,
    };
    let (mut store, _sections) = accepted_store_sections(
        8,
        |number| {
            if number == 0 {
                (printed("中".as_bytes(), 8, 8), Some(1))
            } else {
                simple_line(number)
            }
        },
        reserve,
    );
    assert!(store.blocks[0].has_units());
    assert!(store.blocks[0].release_body(reserve));
    let need = Need::full(reserve);
    assert_eq!(store.count(4), Err(need));
    assert!(
        store.blocks[0].other.is_none(),
        "no partial count is recorded"
    );
    assert_eq!(store.rows_at(4), Err(need));
    assert_eq!(store.rows_from(0, 4).map(|_| ()), Err(need));
    assert_eq!(store.index_of(0, 0, 4), Err(need));
    assert_eq!(store.show(1, 4, 0..1), Err(need));
    assert!(
        store.windows.is_empty(),
        "the failed show changes no window"
    );
    store.check().expect("the store stays valid");
}

/// The rows at `width` of a store whose one record's body was released, the
/// index of the row holding `top` among them, and the records read for it.
fn counted_with(top: Option<(LineNo, u32)>, width: usize) -> (u64, Option<u64>, Vec<Need>) {
    let (mut store, sections) = accepted_store_sections(
        8,
        |number| {
            if number == 3 {
                (printed("中abcdefghijk".as_bytes(), 8, 16), Some(2))
            } else {
                simple_line(number)
            }
        },
        A,
    );
    // As the window lets go of it: the lines' forms stay, as one has a unit and
    // came in two rows.
    assert_eq!(
        store.release_recorded(A, ProtectedTail::Between { first: None }),
        WindowOutcome::Applied
    );
    let mut walk = store.height_walk(width, LineNo(256), top);
    let mut needs = Vec::new();
    loop {
        let need = match store.count_height(&mut walk) {
            HeightStep::Done(counted) => return (counted.rows(), counted.top(), needs),
            HeightStep::Need(need) => need,
            HeightStep::Paused | HeightStep::Overflow => panic!("one block is one portion"),
        };
        assert!(needs.is_empty(), "a second read: {need:?}");
        needs.push(need);
        install(&mut store, A, &sections);
    }
}

#[test]
fn a_top_row_within_a_released_line_takes_one_read_and_none_takes_no_more_than_the_count() {
    // The line's second row at its own width, whose rows need no body.
    let top = Some((LineNo(3), 8));
    assert_eq!(counted_with(None, 8), (257, None, vec![]));
    assert_eq!(counted_with(top, 8), (257, Some(4), vec![Need::full(A)]));
    // Its third at half of it, where the count itself takes the body.
    assert_eq!(counted_with(None, 4), (259, None, vec![Need::full(A)]));
    assert_eq!(counted_with(top, 4), (259, Some(5), vec![Need::full(A)]));
}

/// Every block of `store` written as a record of its own, and let go of as the
/// window does: the records, each with what is on the disk.
fn all_released(store: &mut LineStore) -> Vec<(Reserve, Sections)> {
    pack_all(store);
    let records: Vec<_> = (A.id..)
        .take(store.blocks.len())
        .map(|id| {
            let reserve = Reserve { id, ..A };
            (reserve, accept_record(store, reserve))
        })
        .collect();
    for &(reserve, _) in &records {
        assert_eq!(
            store.release_recorded(reserve, ProtectedTail::Between { first: None }),
            WindowOutcome::Applied
        );
    }
    records
}

/// The width changes again while the first of five released records is read
/// for the change before. Its lines hold units, so each record's rows take its
/// body, and memory keeps four bodies: a record read is laid out at the width
/// that stands by then and is not asked for again once its body has left.
#[test]
fn records_released_with_units_are_each_read_once_when_the_width_changes_mid_read() {
    let stored = || {
        let mut store = LineStore::new(usize::MAX, 8);
        for number in 0..5 * 256 {
            let (rows, arrival) = if number % 256 == 3 {
                (printed("中abcdefghijk".as_bytes(), 8, 16), Some(2))
            } else {
                simple_line(number)
            };
            store.push(&rows, number, arrival);
        }
        store
    };
    let mut reference = stored();
    let mut store = stored();
    let records = all_released(&mut store);
    assert_eq!(records.len(), 5);
    let sections = |need: Need| {
        let (_, sections) = records
            .iter()
            .find(|&&(reserve, _)| need == Need::full(reserve))
            .expect("the body of one of the records");
        sections
    };

    let first = store.set_width(4).expect_err("no body is in memory");
    let job = store.take_read_job(first.reserve).expect("the first read");
    assert_eq!(store.set_width(6), Err(first), "nothing is read yet");
    let read = sections(first);
    let done = load(job, &read.prefix, &read.geometry, &read.body).expect("the record verifies");
    assert_eq!(store.finish_read(done), Finished::Installed);
    let mut needs = vec![first];
    let rows = loop {
        match store.rows_at(6) {
            Ok(rows) => break rows,
            Err(need) => {
                assert!(!needs.contains(&need), "read again: {need:?}");
                needs.push(need);
                install(&mut store, need.reserve, sections(need));
            }
        }
    };

    assert_eq!(needs.len(), records.len(), "each record's body was read");
    let read_first = store
        .blocks
        .iter()
        .find(|block| block.recorded_reserve() == Some(first.reserve))
        .expect("the record read first");
    let body = store.cache.get(read_first.made);
    assert!(body.is_none(), "the body read first left");
    let mut rows_of = |width| {
        reference.set_width(width).expect("its bodies stand");
        reference.rows_at(width).expect("the reference rows")
    };
    assert_ne!(rows_of(4), rows, "the widths tell the rows apart");
    assert_eq!(rows, rows_of(6));
    store.check().expect("the store stays valid");
}

/// Six records of lines without units, whose forms left memory with their
/// bodies, counted at 40 columns by one walk that goes on after each read of
/// forms: how many reads it took, none of a record twice, and the rows. The
/// store is 80 columns wide, or `narrowed` to those 40 before. Another walk
/// then reads nothing and comes to the same rows.
fn six_released_walked_at_half(narrowed: bool) -> (usize, u64) {
    const LINES: u64 = 6 * 256;
    let mut store = LineStore::new(usize::MAX, 80);
    for number in 0..LINES {
        // From 41 cells to 80: two rows at half the width.
        let cells = 41 + usize::try_from(number % 40).expect("a small remainder");
        store.push(&[simple_row(number, cells)], number, Some(1));
    }
    let records = all_released(&mut store);
    assert_eq!(records.len(), 6);
    if narrowed {
        store.set_width(40).expect_err("no forms are in memory");
    }

    let mut walk = store.height_walk(40, LineNo(LINES), None);
    let mut needs = Vec::new();
    let rows = loop {
        let need = match store.count_height(&mut walk) {
            HeightStep::Done(counted) => break counted.rows(),
            HeightStep::Need(need) => need,
            HeightStep::Paused | HeightStep::Overflow => panic!("six blocks are one portion"),
        };
        assert!(!needs.contains(&need), "read again: {need:?}");
        needs.push(need);
        let (reserve, read) = records
            .iter()
            .find(|&&(reserve, _)| need == Need::geometry(reserve))
            .expect("the forms of one of the records");
        let job = store.take_read_job(*reserve).expect("the read");
        let done = load_geometry(job, &read.prefix, &read.geometry).expect("the forms verify");
        assert_eq!(store.finish_geometry_status(done), ReadFinish::Installed);
    };
    let mut again = store.height_walk(40, LineNo(LINES), None);
    match store.count_height(&mut again) {
        HeightStep::Done(counted) => assert_eq!(counted.rows(), rows),
        HeightStep::Need(need) => panic!("counted already, and read again: {need:?}"),
        HeightStep::Paused | HeightStep::Overflow => panic!("six blocks are one portion"),
    }
    store.check().expect("the store stays valid");
    (needs.len(), rows)
}

/// The history narrows to half: each record read is laid out so at once.
#[test]
fn a_height_walk_over_six_released_records_reads_the_forms_of_each_once() {
    assert_eq!(six_released_walked_at_half(true), (6, 3072));
}

/// Only the view is half as wide: forms counted leave for others read after
/// them, and neither the walk nor one after it asks for any of them again.
#[test]
fn a_height_walk_at_a_view_s_own_width_goes_on_past_forms_that_left() {
    assert_eq!(six_released_walked_at_half(false), (6, 3072));
}

/// The sums a scrollbar goes by at a view's own width and at the store's stay
/// what the blocks tell (`check` asks each) whatever happens to a block: lines
/// come and leave, a line is taken back, a block is recorded, counted at the
/// view's width and laid out at another.
#[test]
fn the_sums_of_a_scrollbar_follow_every_change_of_a_block() {
    let mut store = LineStore::new(usize::MAX, 80);
    let push = |store: &mut LineStore, lines: std::ops::Range<u64>| {
        for number in lines {
            let cells = 4 + usize::try_from(number % 77).expect("a small remainder");
            store.push(&[simple_row(number, cells)], number, Some(1));
        }
    };
    let checked = |store: &LineStore, what: &str| {
        store
            .check()
            .unwrap_or_else(|wrong| panic!("{what}: {wrong}"));
    };
    let seen = |store: &mut LineStore, what: &str| {
        // By the sums left of those before, then by whole ones.
        checked(store, what);
        for width in [30, 80] {
            let top = store.blocks[store.blocks.len() / 3].base;
            let top = crate::RowId {
                line: LineNo(top),
                sub: 0,
            };
            store.sum_heights(width);
            store.extent(top, width);
        }
        checked(store, what);
    };
    push(&mut store, 0..60 * 256 + 1);
    seen(&mut store, "stored");
    push(&mut store, 60 * 256 + 1..62 * 256 + 1);
    seen(&mut store, "more lines");
    store.pull().expect("the newest line, alone in its block");
    seen(&mut store, "one taken back");
    store.set_limit(42 * 256 + 100);
    assert_eq!(store.fit(0), 0);
    seen(&mut store, "the oldest left");
    pack_all(&mut store);
    let sections = [A, B].map(|reserve| (reserve, accept_record(&mut store, reserve)));
    seen(&mut store, "the oldest and the next recorded");
    for (reserve, sections) in &sections {
        assert_eq!(let_go(&mut store, *reserve), WindowOutcome::Applied);
        install(&mut store, *reserve, sections);
    }
    store.count(30).expect("the bodies are in memory");
    seen(&mut store, "counted");
    store.set_width(50).expect("the bodies are in memory");
    seen(&mut store, "laid out at another width");
}
