//! The everyday sequences end to end: printing, cursor moves, editing,
//! replies, wrapping, erasing with the background, and the other xterm
//! sequences.

use keepdeck_vt::{CursorShape, TermColor, UnderlineStyle};

use crate::support::{cell, cursor, feed, row_text, screen, screen_text, wrapped};

#[test]
fn prints_text_into_grid() {
    let em = screen(10, 3, 0, b"hello");
    assert_eq!(row_text(&em, 0), "hello");
    assert_eq!(cursor(&em), (0, 5));
}

#[test]
fn linefeed_and_carriage_return() {
    let em = screen(10, 3, 0, b"ab\r\ncd");
    assert_eq!(screen_text(&em), ["ab", "cd", ""]);
    assert_eq!(cursor(&em), (1, 2));
}

#[test]
fn cup_positions_cursor() {
    let em = screen(10, 5, 0, b"\x1b[3;4Hx");
    assert_eq!(row_text(&em, 2), "   x");
}

#[test]
fn ech_clears_in_place_without_moving_cursor() {
    let em = screen(10, 2, 0, b"abcdef\x1b[3G\x1b[2X");
    assert_eq!(row_text(&em, 0), "ab  ef");
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn ich_inserts_blank_cells() {
    let em = screen(10, 2, 0, b"abcdef\x1b[3G\x1b[2@");
    assert_eq!(row_text(&em, 0), "ab  cdef");
}

#[test]
fn dch_deletes_cells() {
    let em = screen(10, 2, 0, b"abcdef\x1b[3G\x1b[2P");
    assert_eq!(row_text(&em, 0), "abef");
}

#[test]
fn rep_repeats_last_character() {
    let em = screen(10, 2, 0, b"x\x1b[3b");
    assert_eq!(row_text(&em, 0), "xxxx");
}

#[test]
fn osc_8_hyperlink_attaches_to_cells() {
    let em = screen(10, 2, 0, b"\x1b]8;;https://x.test\x07ab\x1b]8;;\x07c");
    assert_eq!(cell(&em, 0, 0).hyperlink(), Some("https://x.test"));
    assert_eq!(cell(&em, 0, 1).hyperlink(), Some("https://x.test"));
    assert_eq!(cell(&em, 0, 2).hyperlink(), None);
}

#[test]
fn autowrap_carries_into_next_row() {
    let em = screen(4, 3, 0, b"abcdef");
    assert_eq!(screen_text(&em), ["abcd", "ef", ""]);
}

#[test]
fn autowrap_marks_the_continuing_row_wrapped() {
    let em = screen(4, 3, 0, b"abcdef");
    assert!(!wrapped(&em, 0));
    assert!(
        wrapped(&em, 1),
        "the row the line wrapped into continues it"
    );
}

#[test]
fn hard_break_does_not_set_wrapline() {
    let em = screen(4, 3, 0, b"abcd\r\nef");
    assert!(!wrapped(&em, 1));
}

#[test]
fn cursor_style_set_via_decscusr() {
    let mut em = screen(4, 2, 0, b"\x1b[5 q");
    assert_eq!(em.view().cursor().shape, CursorShape::Bar);
    feed(&mut em, b"\x1b[4 q");
    assert_eq!(em.view().cursor().shape, CursorShape::Underline);
    feed(&mut em, b"\x1b[0 q");
    assert_eq!(em.view().cursor().shape, CursorShape::Block);
}

#[test]
fn bce_erase_line_fills_current_background() {
    let em = screen(4, 2, 0, b"abcd\x1b[44m\x1b[1G\x1b[K");
    assert_eq!(cell(&em, 0, 3).bg(), TermColor::Indexed(4));
}

#[test]
fn bce_erase_chars_fills_current_background() {
    let em = screen(4, 2, 0, b"abcd\x1b[44m\x1b[1G\x1b[2X");
    assert_eq!(cell(&em, 0, 1).bg(), TermColor::Indexed(4));
    assert_eq!(cell(&em, 0, 2).bg(), TermColor::Default);
}

#[test]
fn bce_scroll_exposed_row_fills_current_background() {
    let em = screen(4, 2, 0, b"\x1b[44m\n\n");
    assert_eq!(cell(&em, 1, 0).bg(), TermColor::Indexed(4));
}

#[test]
fn bce_default_background_stays_default() {
    let em = screen(4, 2, 0, b"\x1b[1;4mab\x1b[1G\x1b[K");
    let erased = cell(&em, 0, 0);
    assert_eq!(erased.bg(), TermColor::Default);
    assert!(!erased.flags().bold(), "erase takes the background alone");
    assert_eq!(erased.flags().underline_style(), UnderlineStyle::None);
}

#[test]
fn wide_char_occupies_two_cells() {
    let em = screen(6, 2, 0, "漢x".as_bytes());
    assert!(cell(&em, 0, 0).flags().wide_char());
    assert!(cell(&em, 0, 1).flags().wide_char_spacer());
    assert_eq!(cell(&em, 0, 2).base(), 'x');
    assert_eq!(cursor(&em), (0, 3));
}

#[test]
fn narrow_char_still_one_cell() {
    let em = screen(6, 2, 0, b"a");
    assert!(!cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cursor(&em), (0, 1));
}

#[test]
fn reverse_wraparound_backspace_crosses_wrapped_line() {
    let mut em = screen(4, 3, 0, b"\x1b[?45habcdef\x08\x08");
    assert_eq!(cursor(&em), (1, 0));
    feed(&mut em, b"\x08");
    assert_eq!(
        cursor(&em),
        (0, 3),
        "back onto the row the line wrapped from"
    );
    assert!(!wrapped(&em, 1));
    let mut plain = screen(4, 3, 0, b"abcdef\x08\x08");
    assert_eq!(cursor(&plain), (1, 0));
    feed(&mut plain, b"\x08");
    assert_eq!(cursor(&plain), (1, 0), "without ?45 it stays");
}

#[test]
fn decsed_keeps_protected_cells() {
    let em = screen(6, 2, 0, b"a\x1b[1\"qb\x1b[0\"qc\x1b[?2J");
    assert_eq!(row_text(&em, 0), " b");
    let plain = screen(6, 2, 0, b"a\x1b[1\"qb\x1b[0\"qc\x1b[2J");
    assert_eq!(row_text(&plain, 0), "", "ED ignores protection");
}

#[test]
fn decic_and_decdc_shift_columns() {
    let mut em = screen(6, 2, 0, b"abcd\r\nefgh\x1b[1;2H\x1b['}");
    assert_eq!(screen_text(&em), ["a bcd", "e fgh"]);
    feed(&mut em, b"\x1b[2'~");
    assert_eq!(screen_text(&em), ["acd", "egh"]);
}

#[test]
fn sl_and_sr_shift_screen() {
    let mut em = screen(6, 2, 0, b"abcd\r\nefgh\x1b[2 @");
    assert_eq!(screen_text(&em), ["cd", "gh"]);
    feed(&mut em, b"\x1b[ A");
    assert_eq!(screen_text(&em), [" cd", " gh"]);
}

#[test]
fn csi_s_and_u_are_decsc_and_decrc() {
    let em = screen(6, 3, 0, b"\x1b[2;3H\x1b[s\x1b[H\x1b[ux");
    assert_eq!(row_text(&em, 1), "  x");
}

#[test]
fn decrc_after_full_history_scroll_keeps_screen_row() {
    let mut em = screen(4, 3, 2, b"1\r\n2\r\n3\r\n4\r\n5\x1b[2;2H\x1b7");
    feed(&mut em, b"\x1b[3;1H\n\n\n\n\x1b8");
    assert_eq!(
        cursor(&em),
        (1, 1),
        "the saved row is a place on the screen"
    );
}

#[test]
fn decrc_after_a_scroll_keeps_the_screen_row() {
    // DEC's DECRC goes back to the saved place on the screen, whatever
    // scrolled; the history here is not full.
    let mut em = screen(4, 3, 10, b"1\r\n2\r\n3\x1b[3;2H\x1b7");
    feed(&mut em, b"\n\n\x1b[H\x1b8");
    assert_eq!(cursor(&em), (2, 1));
}

#[test]
fn decrc_keeps_the_screen_row_when_eviction_drops_a_long_line() {
    // The full history drops a two-row line for one row scrolled up: the
    // saved row stays where it was.
    let mut em = screen(4, 3, 4, b"abcdefgh\r\nc\r\nd\r\ne\r\nf\r\ng");
    feed(&mut em, b"\x1b[1;1H\x1b7\x1b[3;1H\n\x1b[3;1H\x1b8");
    assert_eq!(cursor(&em), (0, 0));
}

#[test]
fn decrc_after_ed3_goes_to_saved_row_clamped() {
    let mut em = screen(
        4,
        3,
        5,
        b"1\r\n2\r\n3\r\n4\r\n5\x1b[3;2H\x1b7\x1b[3J\x1b[H\x1b8",
    );
    assert_eq!(
        cursor(&em),
        (2, 1),
        "history 2 + row 2, clamped to the last row"
    );
    feed(&mut em, b"x");
    assert_eq!(row_text(&em, 2), "5x");
}

#[test]
fn decrc_restores_underline_off_over_current_style() {
    let em = screen(4, 2, 0, b"\x1b[0m\x1b7\x1b[4:3m\x1b8x");
    assert_eq!(
        cell(&em, 0, 0).flags().underline_style(),
        UnderlineStyle::None
    );
}

#[test]
fn decrc_restores_gl_table_but_not_g_sets() {
    // DECRC goes back to column 0 and brings back DEC graphics in GL; G0
    // still holds US, so SI shows it.
    let em = screen(6, 2, 0, b"\x1b(0\x1b7\x1b(Bqq\x1b8q\x0fq");
    assert_eq!(row_text(&em, 0), "─q");
}

#[test]
fn underline_colour_without_underline_is_not_stored() {
    let em = screen(4, 2, 0, b"\x1b[58;5;1mx\x1b[4my");
    assert_eq!(cell(&em, 0, 0).underline_color(), None);
    assert_eq!(
        cell(&em, 0, 1).underline_color(),
        Some(TermColor::Indexed(1))
    );
}

#[test]
fn decaln_fills_e() {
    let em = screen(3, 2, 0, b"ab\x1b#8");
    assert_eq!(screen_text(&em), ["EEE", "EEE"]);
    assert_eq!(cursor(&em), (0, 0));
}

#[test]
fn irm_inserts_on_print() {
    let em = screen(6, 2, 0, b"abc\x1b[1G\x1b[4hx");
    assert_eq!(row_text(&em, 0), "xabc");
}

#[test]
fn origin_mode_homes_to_region() {
    let mut em = screen(4, 5, 0, b"\x1b[2;4r\x1b[?6h");
    assert_eq!(cursor(&em), (1, 0));
    feed(&mut em, b"\x1b[10;1H");
    assert_eq!(cursor(&em), (3, 0), "clamped to the region");
}

#[test]
fn decstr_keeps_screen_and_resets_pen_and_modes() {
    let mut em = screen(6, 3, 0, b"ab\x1b[1m\x1b[?25l\x1b[?1h\x1b[4h\x1b[!p");
    assert_eq!(row_text(&em, 0), "ab");
    assert!(em.view().cursor().visible);
    assert!(!em.modes().cursor_keys_app);
    feed(&mut em, b"c");
    assert!(!cell(&em, 0, 2).flags().bold());
    assert_eq!(row_text(&em, 0), "abc", "insert mode is off");
}

#[test]
fn decstr_drops_the_link() {
    let em = screen(6, 3, 0, b"\x1b]8;;https://x.test\x07\x1b[!px");
    assert_eq!(cell(&em, 0, 0).hyperlink(), None);
}

#[test]
fn ed1_at_last_column_clears_wrap_of_row_below() {
    let em = screen(4, 3, 0, b"abcdefgh\x1b[1;4H\x1b[1J");
    assert!(!wrapped(&em, 1));
    assert_eq!(row_text(&em, 1), "efgh");
}

#[test]
fn ed1_on_last_row_clears_nothing_below() {
    let em = screen(4, 2, 2, b"abcdefgh\x1b[2;4H\x1b[1J");
    assert_eq!(screen_text(&em), ["", ""]);
}

#[test]
fn rep_repeats_the_last_cluster() {
    let em = screen(10, 2, 0, "e\u{301}\x1b[2b".as_bytes());
    assert_eq!(row_text(&em, 0), "e\u{301}e\u{301}e\u{301}");
}

#[test]
fn rep_after_any_sequence_does_nothing() {
    for between in [&b"\r"[..], b"\x1b[m", b"\x1b7", b"\x1b]0;t\x07"] {
        let mut bytes = b"\x1b[2Gx".to_vec();
        bytes.extend_from_slice(between);
        bytes.extend_from_slice(b"\x1b[3b");
        let em = screen(10, 2, 0, &bytes);
        assert_eq!(row_text(&em, 0).trim(), "x", "after {between:?}");
    }
}

#[test]
fn rep_after_rep_is_noop() {
    let em = screen(10, 2, 0, b"x\x1b[b\x1b[b");
    assert_eq!(row_text(&em, 0), "xx");
}

#[test]
fn rep_of_huge_count_equals_printing_it() {
    for count in [237, 1001] {
        let repeated = screen(10, 4, 5, format!("ab\x1b[{count}b").as_bytes());
        let printed = screen(10, 4, 5, format!("ab{}", "b".repeat(count)).as_bytes());
        assert_eq!(
            crate::support::held_texts(&repeated),
            crate::support::held_texts(&printed)
        );
        assert_eq!(cursor(&repeated), cursor(&printed));
        assert_eq!(
            repeated.view().first(),
            printed.view().first(),
            "count {count}"
        );
    }
}

#[test]
fn regression_rep_after_a_resize_counts_the_repeated_cluster_s_columns() {
    // The resize puts the cursor on `ァ`'s second column and keeps its join
    // state of two: REP repeats `a`, the cell two columns back, one column
    // each, and a count past what changes anything lands as printing it.
    for count in [9, 40] {
        let mut repeated = screen(26, 2, 0, "aァ".as_bytes());
        repeated.resize(3, 5);
        feed(&mut repeated, format!("\x1b[{count}b").as_bytes());
        let mut printed = screen(26, 2, 0, "aァ".as_bytes());
        printed.resize(3, 5);
        feed(&mut printed, "a".repeat(count).as_bytes());
        assert_eq!(
            crate::support::held_texts(&repeated),
            crate::support::held_texts(&printed),
            "count {count}"
        );
        assert_eq!(cursor(&repeated), cursor(&printed), "count {count}");
    }
}

#[test]
fn huge_rep_count_is_bounded() {
    let em = screen(80, 24, 1000, b"x\x1b[2147483647b");
    assert_eq!(row_text(&em, 0).len(), 80);
}

#[test]
fn huge_il_dl_su_sd_counts_clear_the_region() {
    for op in ["L", "M", "S", "T"] {
        let em = screen(
            4,
            3,
            0,
            format!("a\r\nb\r\nc\x1b[1;1H\x1b[2147483647{op}").as_bytes(),
        );
        assert_eq!(screen_text(&em), ["", "", ""], "CSI {op}");
    }
}

#[test]
fn apc_with_non_ascii_prints_the_rest() {
    let em = screen(10, 2, 0, "\x1b_abé1\x1b\\2".as_bytes());
    assert_eq!(row_text(&em, 0), "12");
}

#[test]
fn non_ascii_aborts_csi() {
    let em = screen(10, 2, 0, "\x1b[1é2m".as_bytes());
    assert_eq!(row_text(&em, 0), "2m");
}

#[test]
fn c1_inside_osc_abandons_it() {
    let em = screen(10, 2, 0, "\x1b]8;;u\u{9b}1Gx".as_bytes());
    assert_eq!(row_text(&em, 0), "x");
    assert_eq!(cell(&em, 0, 0).hyperlink(), None);
}

#[test]
fn unregistered_sequences_change_nothing() {
    let em = screen(6, 3, 0, b"\x1b[2;3H\x1b7\x1b[H\x1b[?u\x1b[>4;2mx");
    assert_eq!(row_text(&em, 0), "x", "CSI ? u is not DECRC");
    assert!(!cell(&em, 0, 0).flags().faint());
    assert!(!cell(&em, 0, 0).flags().bold());
}
