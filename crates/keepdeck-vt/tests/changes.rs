//! Changed lines (`take_changes`): a held line is reported when what its
//! number shows changed since the last take.

use keepdeck_vt::{LineNo, VtEmulator};

use crate::support::{feed, screen};

/// Takes the changes twice: the first take clears what feeding the setup
/// left, and the second reports `bytes` alone.
fn changed_by(em: &mut VtEmulator, bytes: &[u8]) -> (bool, Vec<u64>) {
    em.take_changes();
    feed(em, bytes);
    let changes = em.take_changes();
    (
        changes.all,
        changes.lines.iter().map(|line| line.0).collect(),
    )
}

#[test]
fn printing_marks_its_line() {
    let mut em = screen(4, 3, 10, b"");
    assert_eq!(changed_by(&mut em, b"\x1b[2;1Hx"), (false, vec![1]));
}

#[test]
fn full_screen_scroll_reports_new_line_and_keeps_numbers() {
    let mut em = screen(4, 3, 10, b"a\r\nb\r\nc");
    assert_eq!(changed_by(&mut em, b"\n"), (false, vec![3]));
    assert_eq!(em.view().first(), LineNo(0));
}

#[test]
fn region_scroll_marks_the_region() {
    let mut em = screen(4, 4, 10, b"\x1b[2;3r\x1b[3;1H");
    assert_eq!(changed_by(&mut em, b"\n"), (false, vec![1, 2]));
}

#[test]
fn scroll_above_a_status_line_marks_rows_below_the_region() {
    let mut em = screen(4, 4, 10, b"\x1b[4;1HS\x1b[1;3r\x1b[3;1H");
    // Row 0 goes into the history as line 0; lines 1–4 now show other rows.
    assert_eq!(changed_by(&mut em, b"\n"), (false, vec![3, 4]));
}

#[test]
fn a_line_feed_onto_a_continuation_row_marks_it() {
    // `abcdef` wraps `ef` onto row 1. LF, VT and FF from row 0 end the
    // wrap there (xterm's `lineFeed`; IND and NEL leave it): the row's
    // cells stay and its flag changes. Line 0 loses the row, which is line
    // 1 now, and the row below takes the next number: all are reported.
    for bytes in [&b"\x1b[1;1H\n"[..], b"\x1b[1;1H\x0b", b"\x1b[1;1H\x0c"] {
        let mut em = screen(4, 3, 10, b"abcdef");
        assert!(em.view().row(1).wrapped());
        assert_eq!(
            changed_by(&mut em, bytes),
            (false, vec![0, 1, 2]),
            "{bytes:?}"
        );
        assert!(!em.view().row(1).wrapped(), "{bytes:?}");
    }
}

#[test]
fn su_sd_il_dl_ri_mark_moved_rows() {
    for (bytes, expected) in [
        // SU scrolls as a line feed does: the rows keep their numbers.
        (&b"\x1b[S"[..], vec![4]),
        (b"\x1b[T", vec![0, 1, 2, 3]),
        (b"\x1b[3;1H\x1b[L", vec![2, 3]),
        (b"\x1b[3;1H\x1b[M", vec![2, 3]),
        (b"\x1b[H\x1bM", vec![0, 1, 2, 3]),
    ] {
        let mut em = screen(4, 4, 10, b"a\r\nb\r\nc\r\nd");
        assert_eq!(changed_by(&mut em, bytes), (false, expected), "{bytes:?}");
    }
}

#[test]
fn alt_scroll_marks_every_row() {
    let mut em = screen(4, 3, 10, b"\x1b[?1049h\x1b[3;1H");
    assert_eq!(changed_by(&mut em, b"\n"), (false, vec![0, 1, 2]));
}

#[test]
fn rows_changed_then_scrolled_into_history_are_reported() {
    let mut em = screen(4, 2, 10, b"");
    assert_eq!(
        changed_by(&mut em, b"a\r\nb\r\nc\r\nd"),
        (false, vec![0, 1, 2, 3])
    );
}

#[test]
fn evicted_lines_are_not_reported() {
    let mut em = screen(4, 2, 1, b"");
    assert_eq!(
        changed_by(&mut em, b"a\r\nb\r\nc\r\nd"),
        (false, vec![1, 2, 3])
    );
}

#[test]
fn resize_reports_all() {
    let mut em = screen(4, 2, 10, b"");
    em.take_changes();
    em.resize(5, 2);
    assert!(em.take_changes().all);
}

#[test]
fn same_size_resize_reports_nothing() {
    let mut em = screen(4, 2, 10, b"ab");
    em.take_changes();
    em.resize(4, 2);
    let changes = em.take_changes();
    assert!(!changes.all && changes.lines.is_empty());
}

#[test]
fn alt_switch_reports_all() {
    let mut em = screen(4, 2, 10, b"");
    assert!(changed_by(&mut em, b"\x1b[?1049h").0);
    assert!(changed_by(&mut em, b"\x1b[?1049l").0);
    assert!(!changed_by(&mut em, b"\x1b[?1049l").0, "nothing switched");
}

#[test]
fn colour_change_reports_all() {
    let mut em = screen(4, 2, 10, b"");
    for bytes in [
        &b"\x1b]4;1;#123456\x07"[..],
        b"\x1b]10;#123\x07",
        b"\x1b]11;rgb:1/2/3\x07",
        b"\x1b]12;#123\x07",
        b"\x1b]104\x07",
        b"\x1b]104;1\x07",
        b"\x1b]110\x07",
        b"\x1b]111\x07",
        b"\x1b]112\x07",
    ] {
        assert!(changed_by(&mut em, bytes).0, "{bytes:?}");
    }
    assert!(
        !changed_by(&mut em, b"\x1b]11;?\x07").0,
        "a report changes nothing"
    );
    assert!(!changed_by(&mut em, b"\x1b]11;bad\x07").0, "nor a bad spec");
}

#[test]
fn ed3_is_not_all() {
    let mut em = screen(4, 2, 10, b"a\r\nb\r\nc");
    assert_eq!(changed_by(&mut em, b"\x1b[3J"), (false, vec![]));
}

#[test]
fn ris_reports_all() {
    let mut em = screen(4, 2, 10, b"a");
    assert!(changed_by(&mut em, b"\x1bc").0);
}

#[test]
fn the_first_take_reports_all() {
    // Lines stored before anyone took are new to the first taker, as every
    // held line is: nothing was recorded for them.
    let mut em = screen(4, 2, 10, b"a\r\nb\r\nc\r\nd");
    assert!(em.take_changes().all);
    let again = em.take_changes();
    assert!(!again.all && again.lines.is_empty(), "{again:?}");
}

#[test]
fn take_clears() {
    let mut em = screen(4, 2, 10, b"ab");
    em.take_changes();
    let changes = em.take_changes();
    assert!(!changes.all && changes.lines.is_empty());
}

#[test]
fn regression_a_resize_drains_the_rows_it_brings_back() {
    // A grow pulls the history's line back onto the screen; the take after
    // the resize reports it, and nothing is left for the next take.
    let mut em = screen(2, 1, 1, b"   ");
    em.take_changes();
    em.resize(3, 2);
    assert!(em.take_changes().all);
    let again = em.take_changes();
    assert!(!again.all && again.lines.is_empty(), "{again:?}");
}
