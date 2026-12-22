//! Whether a line's last row was full stays with the line: through every width,
//! into the history and back, until its cells are written again.

use std::ops::ControlFlow;

use super::{emulator, feed, full_history_from, newest, x_lines};
use crate::{LineNo, Toward, VtEmulator};

/// The first `count` held lines: their numbers, their texts and whether each
/// was full.
fn told(em: &mut VtEmulator, count: usize) -> Vec<(u64, String, bool)> {
    let mut lines = Vec::new();
    em.scan(LineNo(0), Toward::Newer, |line, text| {
        lines.push((line.0, text.text().trim_end().to_string(), text.filled()));
        ControlFlow::Continue(())
    });
    lines.truncate(count);
    lines
}

/// Whether row `row` of the screen is full.
fn row_filled(em: &VtEmulator, row: usize) -> bool {
    let view = em.view();
    view.row(view.visible_start() + row).filled()
}

#[test]
fn a_line_is_told_full_by_the_width_it_was_printed_at_wherever_it_is() {
    let ascii = |count| "0123456789".chars().cycle().take(count).collect::<String>();
    // The width, a line that is full there, one that is not though it is at
    // another of the widths taken after.
    let cases: [(usize, String, String, &[usize]); 5] = [
        (10, ascii(10), ascii(5), &[20, 10, 5]),
        (20, ascii(20), ascii(10), &[10, 20]),
        (10, ascii(20), ascii(15), &[15, 10, 7, 20, 10]),
        (10, "界".repeat(5), "界".repeat(2), &[20, 5, 10, 4]),
        (10, "界".repeat(10), "界".repeat(7), &[14, 5, 20, 10]),
    ];
    for (cols, full, short, widths) in cases {
        for taken in 0..=widths.len() {
            // Some lines leave the screen before the widths change, some do
            // when it narrows, and the rest after.
            let lines = [&full, &short, &full, &short, &full, &short];
            let input: String = lines.iter().map(|line| format!("{line}\r\n")).collect();
            let mut em = emulator(cols, 5, 1000, input.as_bytes());
            let expected: Vec<(u64, String, bool)> = (0..)
                .zip(lines)
                .map(|(number, line)| (number, line.clone(), line == &full))
                .collect();
            let what = |step: &str| format!("{full} at {cols}, {:?}, {step}", &widths[..taken]);
            assert_eq!(told(&mut em, 6), expected, "{}", what("printed"));
            for &width in &widths[..taken] {
                em.resize(width, 5);
                assert_eq!(told(&mut em, 6), expected, "{}", what("resized"));
            }

            feed(&mut em, b"\r\n\r\n\r\n\r\n");
            assert_eq!(told(&mut em, 6), expected, "{}", what("all left"));
            // Every row comes back to the screen, then leaves it again.
            let width = em.view().cols();
            em.resize(width, 60);
            assert_eq!(em.view().visible_start(), 0, "{}", what("all came back"));
            assert_eq!(told(&mut em, 6), expected, "{}", what("all came back"));
            em.resize(width, 5);
            assert_eq!(told(&mut em, 6), expected, "{}", what("left again"));
        }
    }
}

#[test]
fn a_row_written_after_a_resize_is_told_by_the_new_width() {
    let resized = || {
        let mut em = emulator(10, 4, 100, b"0123456789\r\nz");
        em.resize(20, 4);
        assert!(row_filled(&em, 0));
        em
    };
    let writes: [&[u8]; 6] = [
        b"\x1b[H0123456789",
        b"\x1b[1;5H4",
        "\x1b[1;5H界".as_bytes(),
        b"\x1b[1;15H\x1b[X",
        b"\x1b[1;15H\x1b[@",
        b"\x1b[1;15H\x1b[P",
    ];
    for written in writes {
        let mut em = resized();
        feed(&mut em, written);
        let written = String::from_utf8_lossy(written);
        assert!(!row_filled(&em, 0), "{written:?}");
    }

    let mut em = resized();
    feed(&mut em, b"\x1b[H01234567890123456789");
    assert!(row_filled(&em, 0), "full at the new width");

    // The row moves down with its cells as they were.
    let mut em = resized();
    feed(&mut em, b"\x1b[T");
    assert!(!row_filled(&em, 0) && row_filled(&em, 1));

    // The row is blank, in place of one that was full.
    let mut em = resized();
    feed(&mut em, b"\x1b[H\x1b[M\x1b[L");
    assert!(!row_filled(&em, 0));
}

#[test]
fn a_row_that_lost_its_text_is_not_full_and_one_that_lost_none_stays() {
    // The width, a row the cursor stays on, the width it is cut to, and what
    // is left of it.
    let cases = [
        (10, "0123456789", 5, "01234", false),
        (10, "0123456", 5, "01234", false),
        (6, "abcd界", 5, "abcd", false),
        // `कोः` takes three columns, the last of them empty.
        (4, "aकोः", 3, "aकोः", true),
    ];
    for (alternate, (cols, text, cut, left, filled)) in [false, true]
        .into_iter()
        .flat_map(|alternate| cases.map(|case| (alternate, case)))
    {
        let what = format!("{text}, alternate {alternate}");
        let mut em = emulator(cols, 3, 100, b"");
        if alternate {
            feed(&mut em, b"\x1b[?1049h");
        }
        feed(&mut em, text.as_bytes());
        for width in [cut, cols, cols * 2] {
            em.resize(width, 3);
            assert_eq!(row_filled(&em, 0), filled, "{what} at {width}");
            assert_eq!(told(&mut em, 1)[0].1, left, "{what} at {width}");
        }

        // Widened and cut back, it lost nothing.
        let mut em = emulator(cut, 3, 100, b"");
        if alternate {
            feed(&mut em, b"\x1b[?1049h");
        }
        feed(&mut em, "x".repeat(cut).as_bytes());
        for width in [cols, cut, cols] {
            em.resize(width, 3);
            assert!(row_filled(&em, 0), "{what}: {cut} x at {width}");
        }
    }
}

#[test]
fn a_full_line_that_comes_back_unchanged_counts_what_it_did_and_a_row_written_there_does_not() {
    // 100 `x` came in one full row and take two at 80. At 26 rows the screen
    // has all of the line, at 25 its last row alone, which its head joins at
    // 26.
    let whole = "x".repeat(100);
    let ways: [&[usize]; 3] = [&[26], &[25], &[25, 26]];
    for way in ways {
        let height = way[way.len() - 1];
        let last_row = height - 24;
        let taller = |em: &mut VtEmulator| {
            for &rows in way {
                em.resize(80, rows);
            }
        };
        let mut em = full_history_from(100, 100, &[]);
        for cycle in 0..2 {
            taller(&mut em);
            assert!(row_filled(&em, last_row - 1), "{way:?}, {cycle}");
            em.resize(80, 24);
            assert_eq!(em.check(0), Ok(0), "{way:?}, {cycle}: no line left");
            assert_eq!(newest(&mut em, 1), [(9999, whole.clone())]);
        }

        // The same letter written again: the row is not full at 80, so the
        // line is not the one it was.
        taller(&mut em);
        feed(
            &mut em,
            format!("\x1b[{last_row};5Hx\x1b[{height};4H").as_bytes(),
        );
        assert!(!row_filled(&em, last_row - 1), "{way:?}");
        em.resize(80, 24);
        assert_eq!(em.check(0), Ok(1), "{way:?}: one old line left");
        let expected = match height {
            26 => vec![(9999, whole.clone())],
            _ => vec![(9999, "x".repeat(80)), (10_000, "x".repeat(20))],
        };
        assert_eq!(x_lines(&mut em), expected, "{way:?}");
    }
}

#[test]
fn a_line_printed_again_after_ed3_keeps_its_number_and_tells_its_new_width() {
    let text = b"a\r\n0123456789\r\nb\r\nc\r\nd";
    for (cols, filled) in [(10, true), (20, false)] {
        let mut em = emulator(10, 2, 100, text);
        let line = |filled| (1, "0123456789".to_string(), filled);
        let before = told(&mut em, 5);
        assert_eq!(before[1], line(true));
        em.resize(cols, 2);
        assert_eq!(told(&mut em, 5), before, "at {cols}");

        feed(&mut em, b"\x1b[2J\x1b[H\x1b[3J");
        feed(&mut em, text);
        em.close_frame();
        let mut expected = before;
        expected[1] = line(filled);
        assert_eq!(told(&mut em, 5), expected, "printed again at {cols}");
    }
}
