//! The width change on the main screen: xterm's reflow (`Buffer._reflow*`,
//! `BufferReflow.ts`), which rewraps every line but the cursor's.

use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, Toward};

use crate::support::{
    cell, cursor, feed, held_lines, held_texts, row_text, screen, screen_text, wrapped,
};

#[test]
fn narrowing_keeps_the_cursor_row_and_cuts_its_line() {
    // `_reflowSmaller` skips the cursor's line (Buffer.ts:366-371); the cut
    // follows (Buffer.ts:244-252).
    let mut em = screen(6, 3, 10, b"abcdef");
    em.resize(4, 3);
    assert_eq!(held_texts(&em), ["abcd", "", ""]);
}

#[test]
fn narrowing_rewraps_lines_above_the_cursor() {
    // `reflowSmallerGetNewLineLengths` and the copy (Buffer.ts:373-420); with
    // no history the cursor moves down and the bottom row goes
    // (Buffer.ts:441-448).
    let mut em = screen(6, 3, 10, b"abcdef\r\nz");
    em.resize(4, 3);
    assert_eq!(held_texts(&em), ["abcd", "ef", "z"]);
    assert_eq!(cursor(&em), (2, 1));
}

#[test]
fn widening_pulls_history_down_and_keeps_the_cursor_row() {
    // `reflowLargerGetLinesToRemove` rejoins the line; one row less is taken
    // from the history (`_reflowLargerAdjustViewport`, Buffer.ts:322-341).
    let mut em = screen(4, 3, 10, b"abcdefgh\r\nxy\r\nz");
    assert_eq!(em.view().held(), 4);
    em.resize(8, 3);
    assert_eq!(held_texts(&em), ["abcdefgh", "xy", "z"]);
    assert_eq!(cursor(&em), (2, 1));
}

#[test]
fn widening_after_narrowing_keeps_closed_history_and_visible_rows() {
    let mut input = vec![b'x'; 1024];
    input.extend_from_slice(b"\r\nY\r\ni\r\nj");
    let mut em = screen(1024, 2, 2, &input);
    assert_eq!(screen_text(&em), ["i", "j"]);

    em.resize(2, 2);
    em.resize(3, 2);
    assert_eq!(em.view().first(), LineNo(0));
    assert_eq!(em.view().visible_start(), 343);
    assert_eq!(screen_text(&em), ["i", "j"]);
    let mut expected = vec!["xxx".to_string(); 341];
    expected.push("x".to_string());
    expected.extend(["Y", "i", "j"].map(str::to_string));
    assert_eq!(held_texts(&em), expected);

    em.resize(1024, 2);
    assert_eq!(em.view().first(), LineNo(0));
    assert_eq!(screen_text(&em), ["i", "j"]);
    assert_eq!(
        held_texts(&em),
        vec![
            "x".repeat(1024),
            "Y".to_string(),
            "i".to_string(),
            "j".to_string()
        ]
    );
}

#[test]
fn growing_height_keeps_the_arrival_height_of_a_partly_returned_line() {
    let mut input = vec![b'x'; 1024];
    input.extend_from_slice(b"\r\nY\r\ni\r\nj");
    let mut em = screen(1024, 2, 300, &input);
    em.resize(2, 2);
    em.resize(2, 4);

    assert_eq!(screen_text(&em), ["xx", "Y", "i", "j"]);
    let lines = held_lines(&mut em);
    let content: String = lines.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(content, format!("{}Yij", "x".repeat(1024)));
}

#[test]
fn widening_pulls_a_history_row_back_to_the_screen() {
    let mut em = screen(4, 3, 10, b"H\r\nabcdef\r\nB\x1b[1;2H\x1b7\x1b[3;2H");
    assert_eq!(screen_text(&em), ["abcd", "ef", "B"]);
    assert_eq!(held_texts(&em), ["H", "abcd", "ef", "B"]);
    assert_eq!(em.view().visible_start(), 1);
    assert_eq!(cursor(&em), (2, 1));

    em.resize(8, 3);
    assert_eq!(screen_text(&em), ["H", "abcdef", "B"]);
    assert_eq!(held_texts(&em), ["H", "abcdef", "B"]);
    assert_eq!(em.view().visible_start(), 0);
    assert_eq!(cursor(&em), (2, 1));

    feed(&mut em, b"\x1b[3;3H\x1b8");
    assert_eq!(cursor(&em), (0, 1));
}

#[test]
fn narrowing_rewraps_the_lines_it_popped() {
    // With no history, each row a line gains moves the cursor down and pops
    // the last line (Buffer.ts:441-448). `CircularList.pop` only lowers the
    // list's length, so `_reflowSmaller` goes on reading the popped lines by
    // index and rewraps them; only their first rows are lost, as the
    // insertion (Buffer.ts:458-490) no longer holds them.
    // Rewrapping `cccccc` pops it and `bbbbbb`.
    let mut em = screen(6, 3, 100, b"aaaaaa\r\nbbbbbb\r\ncccccc\x1b[H");
    em.resize(2, 3);
    assert_eq!(held_texts(&em), ["aa", "aa", "aa", "bb", "bb", "cc", "cc"]);
    assert_eq!(em.view().visible_start(), 4);
    assert_eq!(cursor(&em), (2, 0));
}

#[test]
fn cursor_after_trailing_blank_keeps_its_column() {
    let mut em = screen(6, 3, 10, b"$ ");
    em.resize(4, 3);
    assert_eq!(cursor(&em), (0, 2));
    em.resize(10, 3);
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn saved_cursor_follows_rewrap() {
    // `savedY = max(savedY - countRemoved, 0)` (Buffer.ts:340).
    let mut em = screen(4, 3, 10, b"abcdefgh\r\nk\x1b7");
    em.resize(8, 3);
    assert_eq!(held_texts(&em), ["abcdefgh", "k", ""]);
    feed(&mut em, b"\x1b[3;3H\x1b8");
    assert_eq!(cursor(&em), (1, 1));
}

#[test]
fn shrinking_over_history_keeps_bottom_rows_and_saved_cursor() {
    let mut em = screen(8, 3, 10, b"H\r\nabcdef\r\nB\r\nC\x1b[2;1H\x1b7\x1b[2;2H");
    assert_eq!(screen_text(&em), ["abcdef", "B", "C"]);
    assert_eq!(held_texts(&em), ["H", "abcdef", "B", "C"]);
    assert_eq!(em.view().visible_start(), 1);
    assert_eq!(cursor(&em), (1, 1));

    em.resize(4, 3);
    assert_eq!(screen_text(&em), ["ef", "B", "C"]);
    assert_eq!(held_texts(&em), ["H", "abcd", "ef", "B", "C"]);
    assert!(wrapped(&em, 0), "ef continues abcd");
    assert!(!wrapped(&em, 1));
    assert!(!wrapped(&em, 2));
    assert_eq!(em.view().visible_start(), 2);
    assert_eq!(cursor(&em), (1, 1));

    feed(&mut em, b"\x1b8");
    assert_eq!(cursor(&em), (1, 0));
    assert_eq!(screen_text(&em), ["ef", "B", "C"]);
}

#[test]
fn shrinking_over_history_keeps_closed_history_and_later_lines() {
    for (tail, history_rows) in [("Y", 302), ("YYY", 303)] {
        let mut input = vec![b'x'; 601];
        input.extend_from_slice(format!("\r\n{tail}\r\ni\r\nj").as_bytes());
        let mut em = screen(600, 2, 3, &input);
        em.resize(2, 2);

        assert_eq!(em.view().first(), LineNo(0));
        assert_eq!(em.view().visible_start(), history_rows);
        assert_eq!(screen_text(&em), ["i", "j"]);
        let mut text = String::new();
        let mut continues = Vec::new();
        em.scan(LineNo(0), Toward::Newer, |_, part| {
            text.push_str(part.text());
            continues.push(part.continues());
            ControlFlow::Continue(())
        });
        assert_eq!(text, format!("{}{tail}ij", "x".repeat(601)));
        assert!(continues.iter().all(|&continues| !continues));

        em.set_history_limit(1);
        assert_eq!(em.view().first(), LineNo(1));
        assert_eq!(em.view().visible_start(), if tail == "Y" { 1 } else { 2 });
        assert_eq!(screen_text(&em), ["i", "j"]);
        let mut remaining = String::new();
        let mut remaining_continues = Vec::new();
        em.scan(LineNo(0), Toward::Newer, |_, part| {
            remaining.push_str(part.text());
            remaining_continues.push(part.continues());
            ControlFlow::Continue(())
        });
        assert_eq!(remaining, format!("{tail}ij"));
        assert!(remaining_continues.iter().all(|&continues| !continues));
    }
}

#[test]
fn shrinking_wide_history_keeps_all_lines_at_the_user_limit() {
    for (short_lines, x_count, long_rows) in [(9870, 20_481, 257), (9871, 20_480, 256)] {
        let mut expected = Vec::with_capacity(short_lines + 26);
        expected.push("FIRST".to_string());
        for number in 1..short_lines {
            expected.push(format!("line {number}"));
        }
        expected.push("x".repeat(x_count));
        expected.push("Y".to_string());
        for v in 0..24 {
            expected.push(format!("v{v:02}"));
        }
        let input = expected.join("\r\n").into_bytes();
        let mut em = screen(160, 24, 10_000, &input);
        let visible: Vec<String> = (0..24).map(|v| format!("v{v:02}")).collect();
        assert_eq!(em.view().first(), LineNo(0));
        assert_eq!(em.view().visible_start(), 10_000);
        assert_eq!(screen_text(&em), visible);

        em.resize(80, 24);
        assert_eq!(em.view().first(), LineNo(0));
        assert_eq!(em.view().visible_start(), 10_128);
        assert_eq!(em.view().held(), 10_152);
        assert_eq!(screen_text(&em), visible);
        let lines = held_lines(&mut em);
        assert_eq!(lines[0], (0, "FIRST".to_string()));
        assert_eq!(lines[1], (1, "line 1".to_string()));
        let expected: Vec<(u64, String)> = expected
            .into_iter()
            .enumerate()
            .map(|(number, text)| (number as u64, text))
            .collect();
        assert_eq!(lines, expected);
        let long_line = lines[short_lines].0;
        let counted = {
            let view = em.view();
            view.rows(0..view.held())
                .filter(|shown| shown.id.line.0 == long_line)
                .count()
        };
        assert_eq!(counted, long_rows);

        feed(&mut em, b"\x1b[H");
        em.resize(80, 23);
        assert_eq!(em.view().first(), LineNo(0));
        assert_eq!(em.view().visible_start(), 10_128);
        assert_eq!(em.view().held(), 10_151);
        assert_eq!(screen_text(&em), visible[..23].to_vec());
        let lines = held_lines(&mut em);
        assert_eq!(lines.as_slice(), &expected[..expected.len() - 1]);
    }
}

#[test]
fn shrinking_without_history_moves_cursor_and_drops_bottom_row() {
    let mut em = screen(8, 3, 10, b"abcdef\r\nB\r\nC\x1b[2;1H\x1b7\x1b[2;2H");
    assert_eq!(screen_text(&em), ["abcdef", "B", "C"]);
    assert_eq!(held_texts(&em), ["abcdef", "B", "C"]);
    assert_eq!(em.view().visible_start(), 0);
    assert_eq!(cursor(&em), (1, 1));

    em.resize(4, 3);
    assert_eq!(screen_text(&em), ["abcd", "ef", "B"]);
    assert_eq!(held_texts(&em), ["abcd", "ef", "B"]);
    assert!(wrapped(&em, 1));
    assert_eq!(em.view().visible_start(), 0);
    assert_eq!(cursor(&em), (2, 1));

    feed(&mut em, b"\x1b8");
    assert_eq!(cursor(&em), (2, 0));
    assert_eq!(screen_text(&em), ["abcd", "ef", "B"]);
}

fn a_input(prefix: &str, count: usize) -> Vec<u8> {
    let mut stream = prefix.as_bytes().to_vec();
    stream.extend_from_slice("a".repeat(count).as_bytes());
    stream.extend_from_slice(b"\r\n");
    stream
}

#[test]
fn shrinking_continuation_over_history_keeps_text_and_closed_numbers() {
    let stream = a_input("H\r\nI\r\n", 4 * 300);
    let mut em = screen(4, 3, 1000, &stream);
    assert_eq!(screen_text(&em), ["aaaa", "aaaa", ""]);

    em.resize(3, 3);
    assert_eq!(screen_text(&em), ["aaa", "aaa", ""]);
    assert_eq!(em.view().first(), LineNo(0));
    assert_eq!(em.view().visible_start(), 400);
    assert_eq!(em.view().held(), 403);
    let mut expected = vec!["H".to_string(), "I".to_string()];
    expected.extend((0..400).map(|_| "aaa".to_string()));
    expected.push(String::new());
    assert_eq!(held_texts(&em), expected);
    let lines = held_lines(&mut em);
    assert_eq!(lines[0], (0, "H".to_string()));
    assert_eq!(lines[1], (1, "I".to_string()));
    let a_text: String = lines
        .iter()
        .skip(2)
        .filter(|(_, text)| !text.is_empty())
        .map(|(_, text)| text.as_str())
        .collect();
    assert_eq!(a_text, "a".repeat(4 * 300));
    let mut parts = Vec::new();
    em.scan(LineNo(0), Toward::Newer, |_, part| {
        let text = part.text();
        if !text.is_empty() && text.bytes().all(|byte| byte == b'a') {
            parts.push((text.len(), part.continues()));
        }
        ControlFlow::Continue(())
    });
    assert_eq!(parts.iter().map(|(len, _)| len).sum::<usize>(), 1200);
    assert!(!parts[0].1);
    assert!(parts.iter().skip(1).all(|(_, continues)| *continues));
}

#[test]
fn narrowing_keeps_a_line_across_the_whole_chain() {
    let mut em = screen(4, 3, 2000, &a_input("", 2400));
    assert_eq!(screen_text(&em), ["aaaa", "aaaa", ""]);

    em.resize(3, 3);
    let mut expected = vec!["aaa".to_string(); 800];
    expected.push(String::new());
    assert_eq!(held_texts(&em), expected);
    assert_eq!(screen_text(&em), ["aaa", "aaa", ""]);
}

#[test]
fn narrowing_limits_the_continuation_chain_to_the_screen_rows() {
    let mut em = screen(4, 2, 2000, &a_input("", 3600));
    assert_eq!(screen_text(&em), ["aaaa", ""]);

    em.resize(3, 2);
    let mut expected = Vec::with_capacity(1202);
    expected.extend((0..341).map(|_| "aaa".to_string()));
    expected.push("a".to_string());
    expected.extend((0..858).map(|_| "aaa".to_string()));
    expected.push("aa".to_string());
    expected.push(String::new());
    assert_eq!(held_texts(&em), expected);
    assert_eq!(screen_text(&em), ["aa", ""]);
}

#[test]
fn shrinking_with_cursor_at_bottom_evicts_the_oldest_history_row() {
    let mut em = screen(4, 3, 1, b"1\r\n2\r\n3\r\n4");
    assert_eq!(screen_text(&em), ["2", "3", "4"]);
    assert_eq!(held_texts(&em), ["1", "2", "3", "4"]);
    assert_eq!(em.view().visible_start(), 1);
    assert_eq!(em.view().first(), LineNo(0));
    assert_eq!(cursor(&em), (2, 1));

    em.resize(4, 2);
    assert_eq!(screen_text(&em), ["3", "4"]);
    assert_eq!(held_texts(&em), ["2", "3", "4"]);
    assert_eq!(em.view().visible_start(), 1);
    assert_eq!(em.view().first(), LineNo(1));
    assert_eq!(cursor(&em), (1, 1));
}

#[test]
fn written_trailing_spaces_rewrap_as_content() {
    // A printed space is content to `getTrimmedLength` (BufferLine.ts:461-468):
    // the line needs a third row at three columns.
    let mut written = screen(4, 3, 10, b"abcdef  \r\nz");
    written.resize(3, 3);
    assert_eq!(held_texts(&written), ["abc", "def", "", "z"]);
    let mut erased = screen(4, 3, 10, b"abcdef\r\nz");
    erased.resize(3, 3);
    assert_eq!(held_texts(&erased), ["abc", "def", "z"]);
}

#[test]
fn wide_char_at_new_edge_moves_to_next_row() {
    // `endsWithWide` (BufferReflow.ts:209-224) and the nulled end
    // (Buffer.ts:431-436).
    let mut em = screen(6, 3, 10, "abcd漢ef\r\nz".as_bytes());
    em.resize(5, 3);
    assert_eq!(held_texts(&em), ["abcd", "漢ef", "z"]);
}

#[test]
fn reflow_counts_the_limit_at_the_arrival_width() {
    // `abcdefgh` arrived in two rows, which is the limit: narrowed to four
    // rows it still counts two, and the history keeps it whole.
    let mut em = screen(4, 2, 2, b"abcdefgh\r\nij\r\nk");
    em.resize(2, 2);
    assert_eq!(held_texts(&em), ["ab", "cd", "ef", "gh", "ij", "k"]);
    assert_eq!(em.view().first(), LineNo(0));
}

#[test]
fn alt_is_cut_not_reflowed() {
    let mut em = screen(6, 3, 10, b"\x1b[?1049habcdef\r\nz");
    em.resize(4, 3);
    assert_eq!(screen_text(&em), ["abcd", "z", ""]);
    em.resize(6, 3);
    assert_eq!(screen_text(&em), ["abcd", "z", ""]);
}

#[test]
fn a_cut_blanks_a_wide_head_left_without_its_spacer() {
    let mut em = screen(5, 2, 10, "\x1b[?1049habc漢".as_bytes());
    em.resize(4, 2);
    assert_eq!(row_text(&em, 0), "abc");
    assert!(!cell(&em, 0, 3).flags().wide_char());
}

#[test]
fn widening_leaves_the_cursor_s_line_wrapped() {
    // `reflowLargerGetLinesToRemove` skips the lines holding the cursor
    // (BufferReflow.ts:46); the program redraws them.
    let mut em = screen(4, 3, 10, b"abcdef");
    em.resize(8, 3);
    assert_eq!(screen_text(&em), ["abcd", "ef", ""]);
    assert_eq!(cursor(&em), (1, 2));
    let mut em = screen(4, 3, 10, b"abcdef\r\nx");
    em.resize(8, 3);
    assert_eq!(screen_text(&em), ["abcdef", "x", ""]);
}

#[test]
fn regression_widening_drops_the_cells_a_wide_cluster_left_when_it_wrapped() {
    // `कोः` takes three columns: at column 2 of four it wraps whole and
    // leaves two empty cells, which are no part of the line.
    let mut em = screen(4, 3, 10, "  कोः\r\nz".as_bytes());
    assert_eq!(held_texts(&em), ["", "कोः", "z"]);
    em.resize(10, 3);
    assert_eq!(held_texts(&em)[0], "  कोः");
    assert_eq!(cell(&em, 0, 2).base(), 'क');
}

#[test]
fn regression_padding_before_a_wrapped_wide_character_stays() {
    // `कोः` fills three of four columns with its padding; `漢` wraps and
    // leaves the fourth. Widening keeps the padding, so `漢` stays where Ink
    // counts it: after three columns.
    let mut em = screen(4, 3, 10, "कोः漢\r\nz".as_bytes());
    em.resize(3, 3);
    em.resize(10, 3);
    // The padding reads as a blank.
    assert_eq!(held_texts(&em)[0], "कोः 漢");
    assert_eq!(cell(&em, 0, 3).base(), '漢');
}

#[test]
fn regression_narrowing_steps_over_the_short_rows_wide_clusters_left() {
    // Rows a cluster of four columns wrapped from give fewer cells than
    // the new width; the new rows' lengths are found past them, so no pair
    // is cut in two.
    let mut em = screen(7, 1, 6, b"");
    em.resize(4, 1);
    feed(&mut em, "一\u{1161}ｶﾞ一a\u{1100}가ァ".as_bytes());
    em.resize(5, 1);
    feed(&mut em, b"\x1bD");
    em.resize(3, 1);
    let view = em.view();
    for index in 0..view.held() {
        let row = view.row(index);
        let cells = row.cells();
        for (col, cell) in cells.iter().enumerate() {
            if cell.flags().wide_char_spacer() {
                assert!(
                    col > 0 && cells[col - 1].flags().wide_char(),
                    "held row {index}: a spacer at {col} without its head"
                );
            }
        }
    }
    // The cluster's fourth column, padding, goes on to the next row.
    assert_eq!(held_texts(&em)[3..6], ["a", "ᄀ가", " ァ"]);
}

#[test]
fn regression_narrowing_reads_cells_a_row_moved_left_before_they_move() {
    // The first row gives five cells (`aaaa` and one of the empty cells the
    // six-column cluster left when it wrapped), fewer than the nine the new
    // first row takes: the second row's cells move left. Copying them in
    // place wrote over the cluster before it was read, and left old cells,
    // a spacer among them, past the second row's new length.
    let mut em = screen(5, 1, 23, "aaaa\u{a960}\u{1100}\u{1100}\u{1161}".as_bytes());
    em.resize(10, 1);
    feed(&mut em, "a\u{30ab}\u{ff9e}a\u{1161}\x1b[L".as_bytes());
    em.resize(9, 1);
    let view = em.view();
    for index in 0..view.held() {
        let row = view.row(index);
        let cells = row.cells();
        for (col, cell) in cells.iter().enumerate() {
            if cell.flags().wide_char_spacer() {
                assert!(
                    col > 0 && cells[col - 1].flags().wide_char(),
                    "held row {index}: a spacer at {col} without its head"
                );
            }
        }
    }
    assert_eq!(
        held_texts(&em)[..2],
        [
            "aaaa \u{a960}\u{1100}\u{1100}\u{1161}",
            " a\u{30ab}\u{ff9e} a"
        ]
    );
}
