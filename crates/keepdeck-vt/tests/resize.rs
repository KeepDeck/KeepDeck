//! Resizing (`Buffer.resize`, `BufferSet.resize`): the clamp, both buffers,
//! the scroll region, and the height through the history.

use keepdeck_vt::LineNo;

use crate::support::{cursor, emulator, feed, held_lines, held_texts, screen, screen_text};

#[test]
fn resize_to_zero_clamps_to_two_by_one() {
    let mut em = emulator(4, 3, 0);
    em.resize(0, 0);
    assert_eq!((em.view().cols(), em.view().visible_rows()), (2, 1));
    feed(&mut em, b"abc\r\n");
}

#[test]
fn new_with_zero_size_clamps_to_two_by_one() {
    let mut em = emulator(0, 0, 0);
    assert_eq!((em.view().cols(), em.view().visible_rows()), (2, 1));
    feed(&mut em, b"abc\r\nd");
    assert_eq!(screen_text(&em), ["d"]);
}

#[test]
fn resize_in_alt_screen_resizes_both_buffers() {
    let mut em = screen(4, 2, 5, b"\x1b[?1049h");
    em.resize(6, 3);
    feed(&mut em, b"\x1b[?1049l\x1b[3;1Habcdef");
    assert_eq!(em.view().cols(), 6);
    assert_eq!(screen_text(&em)[2], "abcdef");
}

#[test]
fn resize_resets_scroll_region() {
    let mut em = screen(4, 24, 10, b"top\x1b[5;20r");
    em.resize(4, 10);
    feed(&mut em, b"\x1b[10;1H\n");
    assert_eq!(held_texts(&em)[0], "top", "the full screen scrolled");
    assert_eq!(em.view().held(), 11);
}

#[test]
fn same_size_resize_keeps_pending_wrap_and_region() {
    let mut em = screen(4, 3, 10, b"\x1b[3;1Hzz\x1b[1;2rabcd");
    em.resize(4, 3);
    feed(&mut em, b"e\n");
    assert_eq!(screen_text(&em), ["e", "", "zz"]);
}

#[test]
fn clamped_to_same_size_still_resets_region() {
    let mut em = screen(2, 3, 10, b"\x1b[3;1Hz\x1b[1;2r");
    em.resize(1, 3);
    feed(&mut em, b"a\x1b[2;1H\n");
    assert_eq!(screen_text(&em), ["a", "", "z"]);
}

#[test]
fn decstbm_outside_screen_is_ignored() {
    let mut em = screen(4, 3, 10, b"\x1b[2;2H\x1b[5;10r");
    assert_eq!(cursor(&em), (1, 1));
    feed(&mut em, b"\x1b[3;1Ha\r\nb");
    assert_eq!(held_texts(&em)[0], "", "the whole screen scrolled");
}

#[test]
fn decstbm_with_top_not_above_bottom_is_ignored() {
    let em = screen(4, 3, 10, b"\x1b[2;2H\x1b[2;2r\x1b[3;2r");
    assert_eq!(cursor(&em), (1, 1));
}

#[test]
fn saved_cursor_is_clamped_on_resize() {
    let mut em = screen(10, 3, 0, b"\x1b[1;9H\x1b7");
    em.resize(4, 3);
    feed(&mut em, b"\x1b[H\x1b8");
    assert_eq!(cursor(&em), (0, 3));
}

#[test]
fn shrink_with_cursor_at_bottom_moves_top_rows_into_history() {
    let mut em = screen(4, 4, 10, b"1\r\n2\r\n3\r\n4");
    em.resize(4, 2);
    assert_eq!(held_texts(&em), ["1", "2", "3", "4"]);
    assert_eq!(screen_text(&em), ["3", "4"]);
}

#[test]
fn shrink_pops_rows_below_cursor_first() {
    let mut em = screen(4, 4, 10, b"1\r\n2\x1b[4;1Hx\x1b[2;2H");
    em.resize(4, 2);
    assert_eq!(
        held_texts(&em),
        ["1", "2"],
        "the rows below the cursor go, whatever they hold"
    );
}

#[test]
fn grow_pulls_rows_back_from_history_when_cursor_is_on_last_line() {
    let mut em = screen(4, 4, 10, b"1\r\n2\r\n3\r\n4");
    em.resize(4, 2);
    em.resize(4, 4);
    assert_eq!(screen_text(&em), ["1", "2", "3", "4"]);
    assert_eq!(em.view().held(), 4);
    assert_eq!(cursor(&em), (3, 1));
}

#[test]
fn grow_with_lines_below_cursor_adds_empty_rows() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\x1b[1;1H");
    em.resize(4, 4);
    assert_eq!(held_texts(&em), ["1", "2", "3", "", ""]);
    assert_eq!(cursor(&em), (0, 0));
}

#[test]
fn shrink_then_grow_restores_screen_when_cursor_at_bottom() {
    let bytes = b"a\r\nb\r\nc\r\nd\r\ne";
    let mut em = screen(4, 5, 10, bytes);
    let before = screen_text(&em);
    em.resize(4, 2);
    em.resize(4, 5);
    assert_eq!(screen_text(&em), before);
}

#[test]
fn alt_shrink_drops_top_rows() {
    let mut em = screen(4, 4, 10, b"\x1b[?1049ha\r\nb\r\nc\r\nd");
    em.resize(4, 2);
    assert_eq!(held_texts(&em), ["c", "d"]);
}

#[test]
fn resize_follows_xterm_through_shrink_and_grow() {
    // The cursor is on row 1: a shrink pops the rows below it, a grow adds
    // empty rows below (`Buffer.ts:160-212`).
    let mut em = screen(4, 4, 10, b"a\r\nb");
    em.resize(4, 2);
    assert_eq!(screen_text(&em), ["a", "b"]);
    em.resize(4, 4);
    assert_eq!(screen_text(&em), ["a", "b", "", ""]);
    assert_eq!(em.view().held(), 4);
}

#[test]
fn resize_follows_xterm_into_and_out_of_history() {
    // The cursor is on the last row: a shrink sends the top rows into the
    // history and a grow brings them back.
    let mut em = screen(4, 3, 10, b"a\r\nb\r\nc");
    em.resize(4, 1);
    assert_eq!(
        (screen_text(&em), em.view().held()),
        (vec!["c".to_string()], 3)
    );
    em.resize(4, 3);
    assert_eq!(screen_text(&em), ["a", "b", "c"]);
}

#[test]
fn resize_keeps_stored_numbers() {
    let mut em = screen(6, 2, 10, b"abcdefgh\r\nij\r\nk\r\nl");
    let before = held_lines(&mut em);
    assert_eq!(before[0], (0, "abcdefgh".to_string()));
    for (cols, rows) in [(3, 2), (11, 3), (2, 2), (6, 2)] {
        em.resize(cols, rows);
        assert_eq!(held_lines(&mut em), before, "{cols}×{rows}");
    }
    assert_eq!(held_texts(&em), ["abcdef", "gh", "ij", "k", "l"]);
}

#[test]
fn grow_pulls_lines_back_with_their_numbers() {
    let mut em = screen(4, 2, 10, b"a\r\nb\r\nc\r\nd");
    assert_eq!(em.view().visible_start(), 2);
    em.resize(4, 4);
    assert_eq!(screen_text(&em), ["a", "b", "c", "d"]);
    assert_eq!(em.view().visible_start(), 0);
    assert_eq!(em.view().first(), LineNo(0));
    let numbers: Vec<u64> = held_lines(&mut em).iter().map(|line| line.0).collect();
    assert_eq!(numbers, [0, 1, 2, 3]);
}

#[test]
fn growing_height_returns_only_the_history_row_the_screen_needs() {
    let mut input = vec![b'x'; 1024];
    input.extend_from_slice(b"\r\nY\r\ni\r\nj");
    let mut em = screen(1024, 2, 2, &input);
    em.resize(2, 2);
    em.resize(2, 3);

    assert_eq!(screen_text(&em), ["Y", "i", "j"]);
    let mut expected = vec!["xx".to_string(); 512];
    expected.extend(["Y", "i", "j"].map(str::to_string));
    assert_eq!(held_texts(&em), expected);
    assert_eq!(em.view().visible_start(), 512);
    assert_eq!(em.view().first(), LineNo(0));
    let lines = held_lines(&mut em);
    assert_eq!(
        lines,
        vec![
            (0, "x".repeat(1024)),
            (1, "Y".to_string()),
            (2, "i".to_string()),
            (3, "j".to_string())
        ]
    );
}

#[test]
fn growing_height_fills_with_one_history_row_and_leaves_blanks() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\x1b7");
    assert_eq!(screen_text(&em), ["2", "3"]);
    assert_eq!(held_texts(&em), ["1", "2", "3"]);
    assert_eq!(cursor(&em), (1, 1));

    em.resize(4, 5);
    assert_eq!(screen_text(&em), ["1", "2", "3", "", ""]);
    assert_eq!(em.view().visible_start(), 0);
    assert_eq!(cursor(&em), (2, 1));

    feed(&mut em, b"\x1b[1;1H\x1b8");
    assert_eq!(cursor(&em), (2, 1));
}
