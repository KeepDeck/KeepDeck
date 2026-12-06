//! ED3 and RIS (`eraseInDisplay` 3, `fullReset`): the history leaves and the
//! line numbers stay unique.

use keepdeck_vt::{CursorShape, LineNo, MouseTracking};

use crate::support::{cell, cursor, feed, held_texts, screen, screen_text};

#[test]
fn ed3_clear_scrollback_advances_evicted_anchor() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\r\n4");
    assert_eq!(em.view().first(), LineNo(0));
    feed(&mut em, b"\x1b[3J");
    assert_eq!(em.view().first(), LineNo(2));
}

#[test]
fn ed3_drains_history_and_advances_first() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\r\n4");
    feed(&mut em, b"\x1b[3J");
    assert_eq!(held_texts(&em), ["3", "4"], "the screen is untouched");
}

#[test]
fn ed3_in_alt_is_noop() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\x1b[?1049hx");
    let first = em.view().first();
    feed(&mut em, b"\x1b[3J");
    assert_eq!(em.view().first(), first);
    assert_eq!(screen_text(&em), ["", " x"]);
    feed(&mut em, b"\x1b[?1049l");
    assert_eq!(em.view().held(), 3, "the main history stays");
}

#[test]
fn ris_drains_history_and_keeps_line_numbers_unique() {
    let mut em = screen(4, 2, 10, b"1\r\n2\r\n3\r\n4");
    feed(&mut em, b"\x1bc");
    assert_eq!(em.view().first(), LineNo(2));
    assert_eq!(held_texts(&em), ["", ""]);
    assert_eq!(cursor(&em), (0, 0));
}

#[test]
fn ris_resets_modes_charsets_pen_and_mouse() {
    let mut em = screen(
        6,
        2,
        0,
        b"\x1b[?1h\x1b[?2004h\x1b[?1004h\x1b[?1003h\x1b[?2026h\x1b(0\x1b[1m\x1b[?7l\x1bc",
    );
    let modes = em.modes();
    assert!(!modes.cursor_keys_app && !modes.bracketed_paste && !modes.focus_reporting);
    assert!(!modes.synchronized_output);
    assert_eq!(modes.mouse.tracking, MouseTracking::Off);
    feed(&mut em, b"qqqqqqq");
    assert_eq!(
        screen_text(&em),
        ["qqqqqq", "q"],
        "US ASCII, wrapping again"
    );
    assert!(!cell(&em, 0, 0).flags().bold());
}

#[test]
fn ris_keeps_lnm_cursor_shape_blink_and_palette() {
    let mut em = screen(6, 2, 0, b"\x1b[20h\x1b[6 q\x1b[?25l\x1bc");
    assert_eq!(em.view().cursor().shape, CursorShape::Bar);
    assert!(
        !em.view().cursor().visible,
        "only DECSTR shows the cursor again"
    );
    feed(&mut em, b"ab\n");
    assert_eq!(cursor(&em), (1, 0), "LNM stays");
}

#[test]
fn ris_leaves_alt_screen() {
    let mut em = screen(6, 2, 0, b"main\x1b[?1049halt\x1bc");
    assert!(!em.modes().alt_screen);
    assert_eq!(screen_text(&em), ["", ""]);
    feed(&mut em, b"\x1b[?1049h\x1b[?1049l");
    assert_eq!(
        screen_text(&em),
        ["", ""],
        "the alternate screen was cleared too"
    );
}
