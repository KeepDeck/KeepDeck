//! The history: what a scroll sends into it, its limit, and the line numbers
//! that run on past evicted lines (`BufferService.scroll`).

use keepdeck_vt::{LineNo, RowId, TermColor};

use crate::support::{cell, emulator, feed, held_lines, held_texts, screen, screen_text};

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
fn su_never_reaches_history() {
    let em = screen(4, 2, 10, b"a\r\nb\x1b[2S");
    assert_eq!(em.view().held(), 2);
    assert_eq!(screen_text(&em), ["", ""]);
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
