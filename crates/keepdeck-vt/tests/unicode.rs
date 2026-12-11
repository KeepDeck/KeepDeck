//! Printing by grapheme cluster as Ink counts them: joins, widening and
//! narrowing, padding, dropped default-ignorables, the join state, and the
//! wide-pair hygiene (xterm's `print`, `InputHandler.ts:507-646`).

use keepdeck_vt::{TermColor, VtEmulator};

use crate::support::{cell, cursor, emulator, feed, row_text, screen};

/// Every screen cell's text and width flags, for pair checks.
fn pairs_hold(em: &VtEmulator) -> bool {
    let view = em.view();
    view.rows(0..view.held()).all(|shown| {
        let cells = shown.row.cells();
        cells.iter().enumerate().all(|(i, cell)| {
            let head_ok = !cell.flags().wide_char()
                || cells
                    .get(i + 1)
                    .is_some_and(|next| next.flags().wide_char_spacer());
            let tail_ok =
                !cell.flags().wide_char_spacer() || (i > 0 && cells[i - 1].flags().wide_char());
            head_ok && tail_ok
        })
    })
}

/// Where a lone U+0301 stands on the screen, if anywhere.
fn lone_mark(em: &VtEmulator) -> Option<(usize, usize)> {
    let view = em.view();
    (0..view.visible_rows()).find_map(|row| {
        (0..view.cols())
            .find_map(|col| (cell(em, row, col).base() == '\u{301}').then_some((row, col)))
    })
}

#[test]
fn combining_mark_joins_previous_cell() {
    let em = screen(6, 2, 0, "e\u{301}x".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['\u{301}']);
    assert_eq!(cell(&em, 0, 1).base(), 'x');
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn combining_mark_after_wide_char_joins_the_head() {
    let em = screen(6, 2, 0, "漢\u{301}".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['\u{301}']);
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn vs16_widens_text_emoji_to_two_cells() {
    let em = screen(6, 2, 0, "❤\u{FE0F}".as_bytes());
    assert!(cell(&em, 0, 0).flags().wide_char());
    assert!(cell(&em, 0, 1).flags().wide_char_spacer());
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn vs16_at_right_edge_moves_cluster_to_next_line() {
    let em = screen(4, 3, 0, "abc❤\u{FE0F}".as_bytes());
    assert_eq!(row_text(&em, 0), "abc");
    assert_eq!(row_text(&em, 1), "❤\u{FE0F}");
    assert!(cell(&em, 1, 0).flags().wide_char());
    assert_eq!(cursor(&em), (1, 2));
}

#[test]
fn vs16_filling_the_last_two_columns_stays_on_the_line() {
    let em = screen(4, 3, 0, "ab❤\u{FE0F}".as_bytes());
    assert_eq!(row_text(&em, 0), "ab❤\u{FE0F}");
    assert!(cell(&em, 0, 2).flags().wide_char());
    assert_eq!(cursor(&em), (0, 4), "a wrap pending");
}

#[test]
fn vs16_at_right_edge_without_autowrap_is_dropped() {
    let em = screen(4, 3, 0, "\x1b[?7labc❤\u{FE0F}".as_bytes());
    assert_eq!(row_text(&em, 0), "abc❤");
    assert!(cell(&em, 0, 3).joined().is_empty());
    assert!(!cell(&em, 0, 3).flags().wide_char());
}

#[test]
fn zwj_sequence_is_one_two_cell_cluster() {
    let em = screen(6, 2, 0, "👨\u{200D}👩\u{200D}👧".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined().len(), 4);
    assert!(cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn emoji_modifier_joins_its_base() {
    let em = screen(6, 2, 0, "☝\u{1F3FD}".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['\u{1F3FD}']);
    assert!(cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn regional_indicator_pair_is_one_flag() {
    let em = screen(6, 2, 0, "🇺🇦".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['🇦']);
    assert!(cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn third_regional_indicator_starts_new_cluster() {
    let em = screen(6, 2, 0, "🇺🇦🇺".as_bytes());
    assert_eq!(cell(&em, 0, 2).base(), '🇺');
    assert_eq!(cursor(&em), (0, 3));
}

#[test]
fn keycap_is_one_two_cell_cluster() {
    let em = screen(6, 2, 0, "1\u{FE0F}\u{20E3}".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['\u{FE0F}', '\u{20E3}']);
    assert!(cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn spacing_vowel_sign_widens_its_cluster() {
    let em = screen(6, 2, 0, "कि".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['\u{93F}']);
    assert!(cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn conjunct_is_one_narrow_cell() {
    let em = screen(6, 2, 0, "क्ष".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['\u{94D}', '\u{937}']);
    assert!(!cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cursor(&em), (0, 1));
}

#[test]
fn hangul_jamo_join_into_one_syllable() {
    let em = screen(6, 2, 0, "\u{1100}\u{1161}\u{11A8}".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['\u{1161}', '\u{11A8}']);
    assert!(cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn cluster_wider_than_two_pads_its_columns() {
    let em = screen(8, 2, 0, "कोःx".as_bytes());
    assert!(cell(&em, 0, 0).flags().wide_char());
    assert!(cell(&em, 0, 1).flags().wide_char_spacer());
    assert_eq!(cell(&em, 0, 2).base(), ' ', "padding");
    assert_eq!(cell(&em, 0, 3).base(), 'x');
    assert_eq!(cursor(&em), (0, 4));
}

#[test]
fn padding_wraps_with_its_cluster() {
    let em = screen(4, 3, 0, "abकोः".as_bytes());
    assert_eq!(row_text(&em, 0), "ab");
    assert_eq!(cell(&em, 1, 0).joined(), ['\u{94B}', '\u{903}']);
    assert!(cell(&em, 1, 0).flags().wide_char());
    assert_eq!(cursor(&em), (1, 3));
}

#[test]
fn regression_a_mark_after_a_resize_joins_only_a_cluster_of_the_join_state_s_span() {
    // `ᄀᄀ가` takes four columns and leaves a join state of 4. The resize
    // moves the cursor but keeps the join state: the cell four columns back
    // is now `⏭`, two columns wide, and the mark must not join it as a
    // cluster of four.
    let mut em = emulator(2, 1, 0);
    em.resize(9, 1);
    feed(&mut em, "aｦ⏭\u{1100}\u{1100}\u{1161}".as_bytes());
    em.resize(6, 7);
    feed(&mut em, "\u{BC1}".as_bytes());
    assert!(pairs_hold(&em));
}

#[test]
fn narrowing_steps_the_cursor_back() {
    let em = screen(6, 2, 0, "❤\u{FE0F}\u{200D}x".as_bytes());
    assert!(!cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cell(&em, 0, 1).base(), 'x');
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn default_ignorable_alone_takes_no_cell() {
    assert_eq!(row_text(&screen(6, 2, 0, "a\u{200B}b".as_bytes()), 0), "ab");
    let em = screen(6, 2, 0, "\u{200B}".as_bytes());
    assert_eq!(row_text(&em, 0), "");
    assert_eq!(cursor(&em), (0, 0));
}

#[test]
fn dropped_default_ignorable_resets_the_join() {
    let em = screen(6, 2, 0, "a\u{200B}\u{301}".as_bytes());
    assert_eq!(lone_mark(&em), Some((0, 1)));
    assert!(cell(&em, 0, 0).joined().is_empty());
}

#[test]
fn prepended_mark_joins_the_next_character() {
    let em = screen(6, 2, 0, "\u{600}1".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['1']);
    assert_eq!(cursor(&em), (0, 1));
    // Through the ASCII run: only its first byte joins, also when the run
    // comes in a later chunk.
    let mut em = emulator(6, 2, 0);
    feed(&mut em, "\u{600}".as_bytes());
    feed(&mut em, b"12");
    assert_eq!(cell(&em, 0, 0).joined(), ['1']);
    assert_eq!(cell(&em, 0, 1).base(), '2');
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn lone_mark_at_line_start_takes_one_cell() {
    let em = screen(6, 2, 0, "\u{301}x".as_bytes());
    assert_eq!(cell(&em, 0, 1).base(), 'x');
    assert_eq!(cursor(&em), (0, 2));
}

#[test]
fn mark_after_lone_mark_joins_it() {
    let em = screen(6, 2, 0, "\u{301}\u{302}".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['\u{302}']);
    assert_eq!(cursor(&em), (0, 1));
}

#[test]
fn join_state_resets_on_control_csi_esc_and_string_end() {
    for between in [
        "\r",
        "\n",
        "\x18",
        "\x1b[m",
        "\x1b[?u",
        "\x1b7",
        "\x1bPq\x1b\\",
        "\x1bPq\u{9c}",
        "\x1b]0;t\x07",
    ] {
        let em = screen(6, 3, 0, format!("e{between}\u{301}").as_bytes());
        assert!(lone_mark(&em).is_some(), "after {between:?}");
        assert!(cell(&em, 0, 0).joined().is_empty(), "after {between:?}");
    }
}

#[test]
fn combining_mark_after_sgr_does_not_join() {
    let em = screen(6, 2, 0, "e\x1b[1m\u{301}".as_bytes());
    assert_eq!(lone_mark(&em), Some((0, 1)));
}

#[test]
fn mark_after_cr_is_a_lone_mark() {
    let em = screen(6, 2, 0, "e\r\u{301}".as_bytes());
    assert_eq!(lone_mark(&em), Some((0, 0)));
}

#[test]
fn join_survives_a_process_boundary() {
    let mut em = emulator(6, 2, 0);
    feed(&mut em, b"e");
    feed(&mut em, "\u{301}".as_bytes());
    assert_eq!(cell(&em, 0, 0).joined(), ['\u{301}']);
    assert_eq!(cursor(&em), (0, 1));
}

#[test]
fn cluster_cap_drops_extra_joiners() {
    let em = screen(6, 2, 0, format!("e{}", "\u{301}".repeat(40)).as_bytes());
    assert_eq!(cell(&em, 0, 0).joined().len(), 31);
    assert_eq!(cursor(&em), (0, 1));
}

#[test]
fn overwriting_wide_tail_blanks_its_head() {
    let em = screen(6, 2, 0, "漢\x1b[2Gx".as_bytes());
    assert_eq!(cell(&em, 0, 0).base(), ' ');
    assert!(!cell(&em, 0, 0).flags().wide_char());
    assert_eq!(cell(&em, 0, 1).base(), 'x');
    assert!(pairs_hold(&em));
}

#[test]
fn overwriting_wide_head_blanks_its_tail() {
    let em = screen(6, 2, 0, "漢\x1b[1Gx".as_bytes());
    assert_eq!(cell(&em, 0, 0).base(), 'x');
    assert!(!cell(&em, 0, 1).flags().wide_char_spacer());
    assert!(pairs_hold(&em));
}

#[test]
fn decawm_off_overwrite_of_tail_blanks_head() {
    let em = screen(4, 2, 0, "\x1b[?7lab漢x".as_bytes());
    assert_eq!(row_text(&em, 0), "ab x");
    assert!(pairs_hold(&em));
}

#[test]
fn a_run_starting_on_a_tail_blanks_the_pair_even_when_nothing_prints() {
    // The wide character does not fit the last column and is dropped; the
    // pair the cursor stood on is blanked before it.
    let em = screen(4, 2, 0, "\x1b[?7lab漢\x1b[4G字".as_bytes());
    assert_eq!(row_text(&em, 0), "ab");
    assert!(pairs_hold(&em));
}

#[test]
fn hygiene_blanks_take_the_pen() {
    let em = screen(6, 2, 0, "漢\x1b[44m\x1b[2Gx".as_bytes());
    assert_eq!(cell(&em, 0, 0).bg(), TermColor::Indexed(4));
}

#[test]
fn wide_char_at_last_column_wraps_whole() {
    let em = screen(4, 3, 0, "abc漢".as_bytes());
    assert_eq!(row_text(&em, 0), "abc");
    assert!(cell(&em, 1, 0).flags().wide_char());
    assert_eq!(cursor(&em), (1, 2));
}

#[test]
fn wide_char_at_last_column_without_autowrap_is_dropped() {
    let em = screen(4, 3, 0, "\x1b[?7labc漢".as_bytes());
    assert_eq!(row_text(&em, 0), "abc");
    assert_eq!(cursor(&em), (0, 3));
}

#[test]
fn ich_and_dch_never_split_a_pair() {
    for edit in [
        "\x1b[1;3H\x1b[@",
        "\x1b[1;2H\x1b[P",
        "\x1b[1;3H\x1b[P",
        "\x1b[1;2H\x1b[3@",
    ] {
        let em = screen(5, 2, 0, format!("a漢b{edit}").as_bytes());
        assert!(pairs_hold(&em), "{edit:?}: {:?}", row_text(&em, 0));
    }
}

#[test]
fn regression_a_print_cut_on_a_spacer_reads_as_whole() {
    // DECAWM off: 👨 does not fit after ァ and is dropped, leaving the
    // cursor on ァ's second column. xterm prints the run in one call, so
    // the joiners after it join ァ wherever the input was cut.
    let stream = "\x1b[?7lァ👨\u{200d}👩\u{200d}👧".as_bytes();
    let whole = screen(2, 1, 0, stream);
    assert_eq!(row_text(&whole, 0), "ァ\u{200d}\u{200d}");
    for cut in 0..=stream.len() {
        let mut split = emulator(2, 1, 0);
        feed(&mut split, &stream[..cut]);
        feed(&mut split, &stream[cut..]);
        assert_eq!(row_text(&split, 0), row_text(&whole, 0), "cut at {cut}");
    }
}

#[test]
fn a_resize_ends_a_print_run() {
    // xterm prints the write after a resize anew: on ァ's second column,
    // it blanks the pair first.
    let mut em = screen(2, 1, 0, "\x1b[?7lァ👨".as_bytes());
    em.resize(2, 2);
    feed(&mut em, "\u{200d}".as_bytes());
    assert!(!row_text(&em, 0).contains('ァ'), "{:?}", row_text(&em, 0));
}
