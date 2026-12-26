use super::{line_texts, pair_store};
use crate::lines::tests::printed;
use crate::lines::{LineStore, Uneven, Weight};
use crate::{LineNo, Row, RowId};

/// Line 1, `abcdefghij` in 3 rows counted as 2, off the store in `state`.
fn taken(state: usize) -> (LineStore, Vec<Row>, Weight) {
    let mut store = pair_store(2, state);
    let line = store.pull().expect("the newest line");
    let weight = line.weight().expect("a whole line has its weight");
    assert_eq!((line.rows.len(), weight.rows), (3, 2), "state {state}");
    (store, line.rows, weight)
}

#[test]
fn a_line_given_back_unchanged_counts_what_it_did_in_each_state() {
    for state in 0..4 {
        let untouched = pair_store(2, state);
        let (mut store, rows, weight) = taken(state);
        assert_eq!(store.push_again(&rows, 1, weight), Some(2), "state {state}");
        assert_eq!(store.arrival(), untouched.arrival(), "state {state}");
        assert_eq!(store.rows_at(4), untouched.rows_at(4), "state {state}");
        assert_eq!(line_texts(&store, 4), line_texts(&untouched, 4));
        store.check().expect("the store is valid");
    }
}

#[test]
fn the_head_of_a_cut_line_has_the_weight_of_the_whole_in_each_state() {
    for state in 0..4 {
        for cuts in 1..=2 {
            let what = format!("state {state}, {cuts} cuts");
            let untouched = pair_store(2, state);
            let mut store = pair_store(2, state);
            assert!(store.pull_head().is_none(), "{what}: no boundary");
            let mut tail = Vec::new();
            for _ in 0..cuts {
                let cut = store.split_last(1).expect("a row of the tail");
                assert!(!cut.head, "{what}");
                tail = [cut.rows, tail].concat();
            }

            let head = store.pull_head().expect("the rest of the line");
            assert_eq!((head.number, head.head), (1, true), "{what}");
            assert_eq!(head.rows.len(), 3 - cuts, "{what}");
            assert_eq!((store.lines(), store.arrival()), (1, 1), "{what}");
            store.check().expect("the store is valid without it");
            assert!(store.pull_head().is_none(), "{what}: no boundary");

            let weight = head.weight().expect("the whole line's weight");
            let rows = [head.rows, tail].concat();
            store.push_again(&rows, 1, weight);
            assert_eq!(store.arrival(), untouched.arrival(), "{what}");
            assert_eq!(line_texts(&store, 4), line_texts(&untouched, 4), "{what}");
            store.check().expect("the store is valid");
        }
    }
}

#[test]
fn a_line_given_back_changed_counts_its_rows_and_keeps_its_change() {
    let text = |rows: &[Row]| {
        let mut store = LineStore::new(usize::MAX, 4);
        store.push(rows, 1, None);
        line_texts(&store, 4)
    };
    let mut broken = printed(b"abcdefghij", 4, 20);
    broken[0] = Row::of(broken[0].cells().to_vec(), true);
    for (what, rows) in [
        ("a letter", printed(b"abcdefghiJ", 4, 20)),
        ("an attribute", printed(b"abcdefghi\x1b[1mj", 4, 20)),
        (
            "a colour of an empty cell",
            printed(b"abcdefghij\x1b[44m\x1b[K", 4, 20),
        ),
        ("a start that continues", broken),
    ] {
        let (mut store, _, weight) = taken(0);
        assert_eq!(store.push_again(&rows, 1, weight), Some(3), "{what}");
        assert_eq!(store.arrival(), 1 + 3, "{what}");
        assert_eq!(line_texts(&store, 4)[1..], text(&rows), "{what}");
        store.check().expect("the store is valid");
    }
}

#[test]
fn rows_are_told_by_what_lines_came_in_and_not_by_what_they_count() {
    // Each line comes in some rows and counts others, fewer or more.
    let lines: [(&[u8], u32); 4] = [(b"a", 1), (b"bbbbbb", 1), (b"cccccc", 5), (b"d", 1)];
    let mut store = LineStore::new(usize::MAX, 4);
    let (mut uneven, mut places) = (Vec::new(), Vec::new());
    for (line, (text, counted)) in (0..).zip(lines) {
        let rows = printed(text, 4, 20);
        store.push(&rows, line, Some(counted));
        places.extend((0..rows.len() as u32).map(|sub| (line, sub)));
        if rows.len() as u32 != counted {
            uneven.push(Uneven {
                line,
                rows: rows.len() as u32,
                counted,
            });
        }
    }
    assert_eq!(places.len(), 6, "rows of all lines");
    assert_eq!(uneven.len(), 2);

    // The oldest lines leave one by one, uneven ones too.
    for first in 0..4 {
        let held = places.iter().filter(|&&(line, _)| line >= first);
        assert_eq!(store.arrived_rows(&uneven), Some(held.count() as u64));
        for from in first..4 {
            let after = places.iter().filter(|&&(line, _)| line >= from);
            for (offset, &(line, sub)) in after.enumerate() {
                let row = store.arrived_row(LineNo(from), offset as u64, 4, &uneven);
                let expected = RowId {
                    line: LineNo(line),
                    sub,
                };
                assert_eq!(row, Ok(Some(expected)), "{offset} from {from}");
            }
        }
        store.evict();
    }
    assert_eq!(store.arrived_rows(&uneven), Some(0), "no line is held");
}
