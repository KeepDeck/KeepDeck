//! The history: what a scroll sends into it, its limit, and the line numbers
//! that run on past evicted lines (`BufferService.scroll`).

use keepdeck_vt::{LineNo, RowId, TermColor, VtEmulator};

use crate::support::{
    cell, cursor, emulator, feed, held_lines, held_text, held_texts, screen, screen_text,
};

/// `count` numbered lines, one per row.
fn lines(count: usize) -> Vec<u8> {
    (0..count)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("\r\n")
        .into_bytes()
}

#[test]
fn scrollback_caps_and_counts_evictions() {
    let em = screen(4, 2, 3, &lines(10));
    assert_eq!(em.view().held(), 5);
    assert_eq!(em.view().first(), LineNo(5));
    assert_eq!(held_texts(&em), ["5", "6", "7", "8", "9"]);
}

#[test]
fn no_eviction_under_capacity() {
    let em = screen(4, 2, 10, &lines(5));
    assert_eq!(em.view().held(), 5);
    assert_eq!(em.view().first(), LineNo(0));
}

#[test]
fn full_history_keeps_held_at_limit_plus_rows() {
    let mut em = screen(4, 3, 4, &lines(7));
    for _ in 0..20 {
        feed(&mut em, b"\r\nx");
        assert_eq!(em.view().held(), 7);
    }
}

#[test]
fn line_numbers_continue_across_evictions() {
    let mut em = screen(4, 2, 2, &lines(4));
    let first = em.view().first();
    feed(&mut em, b"\r\na\r\nb\r\nc");
    assert_eq!(em.view().first(), LineNo(first.0 + 3));
}

#[test]
fn scroll_region_not_at_top_never_reaches_history() {
    let em = screen(4, 4, 10, b"\x1b[2;3r\x1b[2;1Ha\r\nb\r\nc\r\nd");
    assert_eq!(em.view().held(), 4);
    assert_eq!(screen_text(&em), ["", "c", "d", ""]);
}

#[test]
fn scroll_region_at_top_with_bottom_above_last_row_pushes_top_into_history() {
    let em = screen(4, 4, 10, b"\x1b[4;1HS\x1b[1;3ra\r\nb\r\nc\r\nd");
    assert_eq!(held_texts(&em), ["a", "b", "c", "d", "S"]);
    assert_eq!(
        screen_text(&em),
        ["b", "c", "d", "S"],
        "the status row keeps its place"
    );
}

#[test]
fn su_scrolls_as_line_feeds_at_the_region_s_bottom_do() {
    let lines = |em: &mut VtEmulator| (held_lines(em), held_texts(em), cursor(em));
    let mut su = screen(4, 3, 10, b"a\r\nb\r\nc\x1b[2S");
    let mut fed = screen(4, 3, 10, b"a\r\nb\r\nc\n\n");
    assert_eq!(held_texts(&su), ["a", "b", "c", "", ""]);
    assert_eq!(cursor(&su), (2, 1), "the cursor stays");
    assert_eq!(lines(&mut su), lines(&mut fed));
}

#[test]
fn su_s_new_rows_are_in_the_erase_fill() {
    let em = screen(4, 2, 10, b"a\x1b[44m\x1b[S");
    assert_eq!(cell(&em, 1, 0).bg(), TermColor::Indexed(4));
}

#[test]
fn su_scrolls_no_more_than_the_region_s_rows() {
    let em = screen(4, 3, 100, b"a\r\nb\r\nc\x1b[9999S");
    assert_eq!(held_texts(&em), ["a", "b", "c", "", "", ""]);
    let em = screen(4, 3, 100, b"\x1b[1;2ra\r\nb\x1b[3;1Hc\x1b[9999S");
    assert_eq!(held_texts(&em), ["a", "b", "", "", "c"]);
}

#[test]
fn su_on_the_alternate_screen_or_below_a_top_margin_drops_rows() {
    let mut em = screen(4, 2, 10, b"x\x1b[?1049ha\r\nb\x1b[2S");
    assert_eq!(held_texts(&em), ["", ""]);
    feed(&mut em, b"\x1b[?1049l");
    assert_eq!(held_texts(&em), ["x", ""], "the main history keeps nothing");
    let em = screen(4, 4, 10, b"a\r\nb\r\nc\r\nd\x1b[2;3r\x1b[S");
    assert_eq!(held_texts(&em), ["a", "c", "", "d"]);
}

#[test]
fn a_line_su_splits_stays_one_line() {
    // `abcd` goes into the history and `ef`, which continues it, stays on
    // the screen, still continuing it: copy reads one line, and a resize
    // keeps it whole.
    let mut em = screen(4, 3, 10, b"x\r\nabcdef\r\n\x1b[S");
    assert_eq!(screen_text(&em), ["ef", "", ""]);
    let lines = [(0, "x".to_string()), (1, "abcdef".to_string())];
    assert_eq!(held_lines(&mut em)[..2], lines);
    em.resize(6, 3);
    assert_eq!(held_lines(&mut em)[..2], lines);
}

#[test]
fn a_scrolled_back_view_stays_on_its_row_over_su_as_over_a_line_feed() {
    for bytes in [&b"\x1b[S"[..], b"\n"] {
        let mut em = screen(4, 3, 10, b"a\r\nb\r\nc");
        let anchor = em.view().rows(1..2).next().expect("row b").id;
        feed(&mut em, bytes);
        let at = em.view().index_of(anchor);
        assert_eq!(held_text(&em, at), "b", "{bytes:?}");
    }
}

#[test]
fn sd_blank_row_ignores_bce() {
    let mut em = emulator(4, 2, 0);
    feed(&mut em, b"a\x1b[44m\x1b[T");
    assert_eq!(screen_text(&em), ["", "a"]);
    assert_eq!(cell(&em, 0, 0).bg(), TermColor::Default);
}

#[test]
fn a_wrapped_line_enters_history_as_one_number() {
    let mut em = screen(4, 2, 10, b"abcdefghij\r\nx\r\ny");
    assert_eq!(
        held_lines(&mut em),
        [
            (0, "abcdefghij".to_string()),
            (1, "x".to_string()),
            (2, "y".to_string())
        ]
    );
    let view = em.view();
    let ids: Vec<(u64, u32)> = view
        .rows(0..view.held())
        .map(|row| (row.id.line.0, row.id.sub))
        .collect();
    assert_eq!(ids, [(0, 0), (0, 1), (0, 2), (1, 0), (2, 0)]);
    let starts: Vec<u32> = view.rows(0..3).map(|row| row.start).collect();
    assert_eq!(starts, [0, 4, 8], "each row's first cell in the line");
    assert_eq!(
        view.index_of(RowId {
            line: LineNo(0),
            sub: 2
        }),
        2
    );
}
