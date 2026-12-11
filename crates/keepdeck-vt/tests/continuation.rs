//! A row continues the row above only while that row is the one it wrapped
//! from: DL, IL, SD, RI and a scroll that sends no row into the history end
//! the continuation of a row they stand under another row or under none, so
//! neither copy nor a resize joins two lines that never were one. Rows they
//! move as one block keep it.

use keepdeck_vt::VtEmulator;

use crate::support::{held_lines, screen, wrapped};

/// The held lines' texts, blank ones left out.
fn texts(em: &mut VtEmulator) -> Vec<String> {
    held_lines(em)
        .into_iter()
        .map(|(_, text)| text)
        .filter(|text| !text.is_empty())
        .collect()
}

/// `bytes` on a screen 4 columns wide and `rows` high leave screen row `row`
/// continuing nothing, and the lines `expected` apart, before a resize to
/// 8 columns and after it.
fn apart(rows: usize, bytes: &[u8], row: usize, expected: &[&str]) {
    let mut em = screen(4, rows, 10, bytes);
    assert!(!wrapped(&em, row), "row {row} continues the one above");
    assert_eq!(texts(&mut em), expected, "before the resize");
    em.resize(8, rows);
    assert_eq!(texts(&mut em), expected, "after the resize");
}

#[test]
fn dl_parts_the_row_it_moves_up_from_the_row_above() {
    apart(4, b"x\r\nabcdefgh\x1b[2;1H\x1b[M", 1, &["x", "efgh"]);
}

#[test]
fn il_parts_the_row_it_pushes_down_from_the_blank_above() {
    apart(4, b"abcdefgh\x1b[2;1H\x1b[L", 2, &["abcd", "efgh"]);
}

#[test]
fn sd_parts_the_row_it_pushes_down_from_the_blank_above() {
    apart(4, b"abcdefgh\x1b[2;4r\x1b[T", 2, &["abcd", "efgh"]);
}

#[test]
fn ri_at_the_region_s_top_parts_the_row_it_pushes_down() {
    apart(4, b"abcdefgh\x1b[2;4r\x1b[2;1H\x1bM", 2, &["abcd", "efgh"]);
}

#[test]
fn a_scroll_below_a_top_margin_parts_the_row_it_moves_up() {
    apart(4, b"x\r\nabcdefgh\x1b[2;4r\x1b[4;1H\n", 1, &["x", "efgh"]);
}

#[test]
fn the_first_row_below_a_region_parts_from_the_row_that_comes_above_it() {
    // The region is rows 0 and 1: `efgh` below it gets another row above by
    // DL, by IL, and by a scroll that sends `x` into the history.
    apart(4, b"x\r\nabcdefgh\x1b[1;2r\x1b[M", 2, &["abcd", "efgh"]);
    apart(4, b"x\r\nabcdefgh\x1b[1;2r\x1b[L", 2, &["x", "efgh"]);
    apart(
        4,
        b"x\r\nabcdefgh\x1b[1;2r\x1b[2;1H\n",
        2,
        &["x", "abcd", "efgh"],
    );
}

/// `bytes` after `x`, `y` and the line `abcdefgh` on a screen 4 columns wide
/// and 5 high leave `efgh`, on screen row `row`, still continuing `abcd`, and
/// the lines `expected`, before a resize to 8 columns and after it. The
/// cursor goes home first: a resize rewraps no line the cursor is on.
fn together(bytes: &[u8], row: usize, expected: &[&str]) {
    let bytes = [&b"x\r\ny\r\nabcdefgh"[..], bytes, b"\x1b[H"].concat();
    let mut em = screen(4, 5, 10, &bytes);
    assert!(wrapped(&em, row), "{bytes:?}: row {row} parted");
    assert_eq!(texts(&mut em), expected, "{bytes:?}: before the resize");
    em.resize(8, 5);
    assert_eq!(texts(&mut em), expected, "{bytes:?}: after the resize");
}

#[test]
fn rows_moved_together_keep_their_continuation() {
    together(b"\x1b[2;1H\x1b[M", 2, &["x", "abcdefgh"]);
    together(b"\x1b[2;1H\x1b[L", 4, &["x", "y", "abcdefgh"]);
    together(b"\x1b[2;5r\x1b[T", 4, &["x", "y", "abcdefgh"]);
    together(b"\x1b[2;5r\x1b[2;1H\x1bM", 4, &["x", "y", "abcdefgh"]);
    together(b"\x1b[2;5r\x1b[5;1H\n", 2, &["x", "abcdefgh"]);
    together(b"\x1b[2;5r\x1b[S", 2, &["x", "abcdefgh"]);
}

#[test]
fn the_first_row_parts_with_or_without_a_line_held_above_it() {
    // The row DL moves up to the screen's top stands under the history's
    // last line, `x`, or, with none held (the history empty, or none kept),
    // under no row: either way it starts a line of its own.
    apart(2, b"x\r\nabcdefgh\x1b[H\x1b[M", 0, &["x", "efgh"]);
    apart(2, b"abcdefgh\x1b[H\x1b[M", 0, &["efgh"]);
    let em = screen(4, 2, 0, b"abcdefgh\x1b[H\x1b[M");
    assert!(!wrapped(&em, 0));
}

#[test]
fn a_row_the_history_takes_is_still_continued() {
    // `abcd` goes into the history by a line feed at the bottom, and the
    // row first on the screen still continues it.
    let mut em = screen(4, 2, 10, b"abcdefgh\n");
    assert!(wrapped(&em, 0));
    assert_eq!(texts(&mut em), ["abcdefgh"]);
}

#[test]
fn the_alternate_screen_s_first_row_starts_a_line_when_its_head_scrolls_off() {
    // A line feed, a wrap and SU scroll `abcd` off the alternate screen:
    // `efgh`, moved up to its top, stands under no row.
    for bytes in [
        &b"\x1b[?1049habcdefgh\n"[..],
        b"\x1b[?1049habcdefghi",
        b"\x1b[?1049habcdefgh\x1b[S",
    ] {
        let em = screen(4, 2, 10, bytes);
        assert!(!wrapped(&em, 0), "{bytes:?}");
    }
}
