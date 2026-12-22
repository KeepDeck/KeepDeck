use super::release::protected_geometry_tests::{pair_store, shaped_pair_store};
use super::release::tests::accepted_store_sections;
use super::release::ReleaseRefusal;
use super::scan_protected_tests::install;
use super::tests::{assert_same_rows_from, line_texts};
use super::{HeightStep, ProtectedTail, WindowOutcome};
use crate::lines::tests::printed;
use crate::lines::Need;
use crate::{LineNo, Reserve};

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
        store.check_release(A, 0),
        Err(ReleaseRefusal::Window),
        "the old window shows A"
    );
    store.release_body(B, 0).expect("record B releases");
    assert!(store.cache.get(made_b).is_none());

    assert_eq!(
        store.show(1, 8, 256..258),
        Err(Need::full(B)),
        "showing the released B needs B's body"
    );
    assert_eq!(
        store.check_release(A, 0),
        Err(ReleaseRefusal::Window),
        "the failed show keeps the old window on A"
    );

    install(&mut store, B, &sections_b);
    store.show(1, 8, 256..258).expect("the new window");
    assert!(
        store.check_release(A, 0).is_ok(),
        "the old window on A is replaced"
    );
    assert_eq!(
        store.check_release(B, 0),
        Err(ReleaseRefusal::Window),
        "the new window shows B"
    );

    store.show(1, 8, 10..10).expect("an empty range");
    assert!(
        store.check_release(B, 0).is_ok(),
        "an empty range removes the view's window"
    );
    store.check().expect("the store stays valid");
    drop(sections_a);
}

#[test]
fn count_indices_and_rows_match_the_reference_on_another_width() {
    let (mut store, sections_a, sections_b) = pair_store(A, B);
    store.release_body(A, 0).expect("record A releases");
    store.release_body(B, 0).expect("record B releases");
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
