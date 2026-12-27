//! The exact height counted in portions, and the index of a top row found
//! on the way.

use std::ops::Range;

use keepdeck_vt::{ExactHeight, ExactStep, LineNo, TargetRow, VtEmulator};

use crate::support::{feed, screen};

/// Lines `numbers`, each ended: of none to 28 cells, every fifth of wide
/// characters.
fn text(numbers: Range<usize>) -> Vec<u8> {
    let line = |n: usize| match n % 5 {
        0 => "中".repeat(n % 13),
        _ => "x".repeat(n % 29),
    };
    numbers
        .flat_map(|n| format!("{}\r\n", line(n)).into_bytes())
        .collect()
}

/// `height` counted to its end: the rows, the top row's index, and where the
/// row at that index is.
fn counted(
    em: &mut VtEmulator,
    width: usize,
    height: &mut ExactHeight,
) -> (u64, Option<u64>, Option<TargetRow>) {
    loop {
        match em.count_exact(height) {
            ExactStep::Done(rows) => {
                let (all, top) = (rows.rows(), rows.top());
                let target = top.and_then(|top| rows.target(top));
                let view = em.view_for_step(width);
                let found = target.map(|mut target| view.target_row(&mut target));
                return (all, top, found);
            }
            ExactStep::Paused => {}
            _ => panic!("all is in memory, and some of it stays held"),
        }
    }
}

#[test]
fn a_top_row_is_found_in_the_history_and_on_the_screen_at_any_width() {
    // The screen on several lines, then within one that began above it.
    for tail in [String::new(), "y".repeat(70)] {
        let mut em = screen(8, 5, 5_000, &text(0..700));
        feed(&mut em, tail.as_bytes());
        for width in [3, 8, 13] {
            let mut height = em
                .view_for_step(width)
                .exact_height(None)
                .expect("a history");
            let (all, none, _) = counted(&mut em, width, &mut height);
            assert_eq!(none, None, "no row was given");

            let edges = [255, 256, 511, 512];
            let lines = (0..=700).filter(|n| n % 37 == 0 || *n > 690 || edges.contains(n));
            for (line, cell) in lines.flat_map(|n| [0, 4, 9, 20, 1_000].map(|cell| (n, cell))) {
                let top = (LineNo(line), cell);
                let view = em.view_for_step(width);
                let row = view.row_holding(top.0, cell).expect("in memory");
                let row = row.expect("held").id;
                let index = view.index_of(row) as u64;
                let mut height = view.exact_height(Some(top)).expect("a history");
                assert_eq!(
                    counted(&mut em, width, &mut height),
                    (all, Some(index), Some(TargetRow::Found(row))),
                    "{top:?} at {width}, the last line {} long",
                    tail.len()
                );
            }
        }
    }
}

#[test]
fn a_top_row_keeps_its_place_while_older_lines_leave_between_portions_and_is_0_once_it_left() {
    const WIDTH: usize = 5;
    // The first portion passes line 9 000 and none before line 5 900. Each
    // limit is told with whether the top row outlives it.
    for (line, limit, held) in [
        (9_000, 14_000, true),
        (5_000, 14_000, true),
        (9_000, 1_000, false),
        (2_000, 5_000, false),
    ] {
        let mut em = screen(8, 5, 30_000, &text(0..10_000));
        // Within a line of 10 cells or more.
        let line = (line..).find(|n| n % 5 != 0 && n % 29 > 10).expect("a long line");
        let top = (LineNo(line), 7);
        let mut height = em
            .view_for_step(WIDTH)
            .exact_height(Some(top))
            .expect("a history");
        let first = em.count_exact(&mut height);
        assert!(matches!(first, ExactStep::Paused), "more is left");

        feed(&mut em, &text(0..10));
        em.set_history_limit(limit);
        let view = em.view_for_step(WIDTH);
        assert!(view.first() > LineNo(0), "older lines left");
        let row = view.row_holding(top.0, top.1).expect("in memory");
        let row = row.map(|row| row.id);
        assert_eq!(row.is_some(), held, "{top:?} under {limit}");
        let index = row.map_or(0, |row| view.index_of(row) as u64);
        let (_, found, at) = counted(&mut em, WIDTH, &mut height);
        assert_eq!(found, Some(index), "{top:?} under {limit}");
        if let Some(row) = row {
            assert_eq!(row.sub, 1, "within its line");
            assert_eq!(at, Some(TargetRow::Found(row)));
        }
    }
}

#[test]
fn a_top_row_below_a_line_a_taller_screen_took_is_followed_through_output() {
    // Line 1 arrived in one row and is laid out in two; the taller screen
    // takes it off the history, and output sends it back with "e0" after it.
    let mut em = screen(8, 4, 100, b"one\r\nabcdefgh\r\ne0\r\ne1\r\ne2\r\ne3");
    em.resize(4, 4);
    em.resize(4, 6);
    let view = em.view_for_step(4);
    assert_eq!(view.visible_start(), 1, "line 1 is on the screen");
    let top = (LineNo(2), 0);
    let mut height = view.exact_height(Some(top)).expect("a history");
    feed(&mut em, b"\r\n1\r\n2\r\n3");
    let row = em.view_for_step(4).row_holding(top.0, top.1);
    let row = row.expect("in memory").expect("held").id;
    assert_eq!(row.line, LineNo(2));
    let found = Some(TargetRow::Found(row));
    assert_eq!(counted(&mut em, 4, &mut height), (7, Some(3), found));
}

/// Feeds `feeds` rows to a screen 4 wide, following after each the rows that
/// hold the cells `tops` now, chosen once and counted anew. Returns the first
/// line held after each.
fn followed(em: &mut VtEmulator, tops: &[(LineNo, u32)], feeds: usize) -> Vec<u64> {
    let mut chosen = Vec::new();
    for (width, &top) in [4, 8]
        .into_iter()
        .flat_map(|w| tops.iter().map(move |t| (w, t)))
    {
        let view = em.view_for_step(width);
        let mut height = view.exact_height(Some(top)).expect("a history");
        let target = match em.count_exact(&mut height) {
            ExactStep::Done(rows) => rows.target(rows.top().expect("a top row")),
            _ => panic!("few rows, all in memory"),
        };
        chosen.push((width, top, height, target.expect("a held row")));
    }
    let mut first = Vec::new();
    for fed in 1..=feeds {
        feed(em, b"\r\n");
        for (width, top, height, target) in &mut chosen {
            let what = format!("{top:?} at {width} after {fed} rows");
            let view = em.view_for_step(*width);
            let row = view.row_holding(top.0, top.1).expect("in memory");
            let at = row.map_or(TargetRow::Lost, |row| TargetRow::Found(row.id));
            assert_eq!(view.target_row(target), at, "{what}");
            // The screen's rows are counted as they stood: a view as wide
            // as the screen alone has the same ones once they left it.
            if *width == 4 {
                let index = row.map_or(0, |row| view.index_of(row.id) as u64);
                assert_eq!(counted(em, *width, height).1, Some(index), "{what}");
            }
        }
        first.push(em.view().first().0);
    }
    first
}

#[test]
fn rows_are_followed_out_of_a_full_history_past_lines_that_count_fewer_rows_than_they_took() {
    let cases: [&[&str]; 3] = [&["abcdefgh"], &["abcdefgh", "ijklmnop"], &["abcdefghijkl"]];
    for long in cases {
        // Four lines fill the history, the last of them `long`, each in one
        // row as wide as the first screen; "e0" is line 4.
        let (cols, count) = (long[0].len(), long.len());
        let old = &["o0", "o1", "o2"][..4 - count];
        let lines = [old, long, &["e0", "e1", "e2", "e3"]].concat();
        let mut em = screen(cols, 4, 4, lines.join("\r\n").as_bytes());
        let rows = count * cols / 4;
        em.resize(4, 4);
        em.resize(4, 4 + rows);
        let view = em.view();
        assert_eq!((view.first().0, view.visible_start()), (0, 4 - count));

        // Each row of the long lines but their first ones, and "e0".
        let mut tops: Vec<_> = (4 - count as u64..4)
            .flat_map(|line| {
                (4..cols as u32)
                    .step_by(4)
                    .map(move |cell| (LineNo(line), cell))
            })
            .collect();
        tops.push((LineNo(4), 0));
        // The long lines go back at no cost; then each row costs a line,
        // until "e0" itself left.
        let feeds = rows + 5;
        let first: Vec<u64> = (1..=feeds)
            .map(|fed| fed.saturating_sub(rows) as u64)
            .collect();
        assert_eq!(followed(&mut em, &tops, feeds), first, "{long:?}");
    }
}

#[test]
fn rows_are_followed_past_a_line_that_was_taken_again_and_changed() {
    let input = b"o0\r\no1\r\no2\r\nabcdefgh\r\ne0\r\ne1\r\ne2\r\ne3";
    let mut em = screen(8, 4, 4, input);
    em.resize(4, 4);
    em.resize(4, 6);
    // Line 3 goes back unchanged, comes to the screen again and is changed:
    // it counts its rows now.
    feed(&mut em, b"\r\n\r\n");
    em.resize(4, 8);
    let view = em.view();
    assert_eq!((view.first().0, view.visible_start()), (0, 3));
    feed(&mut em, b"\x1b[HX\x1b[8;1H");
    let tops = [(LineNo(3), 4), (LineNo(4), 0)];
    assert_eq!(followed(&mut em, &tops, 6), [0, 1, 2, 3, 4, 4]);
}

#[test]
fn a_top_row_of_the_screen_is_followed_into_the_history_and_out_of_it() {
    // "one" is in the history; the next line's three rows are on the screen.
    let mut em = screen(8, 4, 100, b"one\r\nabcdefghijklmnopqrst\r\nend");
    let top = (LineNo(1), 8);
    let mut height = em
        .view_for_step(5)
        .exact_height(Some(top))
        .expect("a history");
    // All the rows it counts leave the screen; their line is laid out anew.
    feed(&mut em, b"\r\n1\r\n2\r\n3\r\n4");
    let row = em.view_for_step(5).row_holding(top.0, top.1);
    let row = row.expect("in memory").expect("held").id;
    let found = Some(TargetRow::Found(row));
    assert_eq!(counted(&mut em, 5, &mut height), (5, Some(2), found));

    em.set_history_limit(4);
    let (rows, index, at) = counted(&mut em, 5, &mut height);
    assert_eq!((rows, index, at), (4, Some(1), found), "\"one\" left");

    em.set_history_limit(1);
    let (rows, index, _) = counted(&mut em, 5, &mut height);
    assert_eq!((rows, index), (1, Some(0)), "its line left, \"end\" is held");
}
