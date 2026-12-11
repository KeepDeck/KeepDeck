//! LNM (mode 20), xterm's `convertEol`: a line feed also returns to column 0.

use keepdeck_vt::{Setup, VtEmulator};

use crate::support::{cursor, feed, screen, wrapped, PALETTE};

fn with_lnm(bytes: &[u8]) -> VtEmulator {
    let mut em = VtEmulator::new(Setup {
        cols: 6,
        rows: 4,
        scrollback: 0,
        palette: PALETTE,
        new_line_mode: true,
        cursor_blink: true,
    });
    feed(&mut em, bytes);
    em
}

#[test]
fn lf_returns_to_column_zero_when_lnm_set() {
    assert_eq!(cursor(&with_lnm(b"ab\n")), (1, 0));
}

#[test]
fn lf_keeps_column_when_lnm_reset() {
    assert_eq!(cursor(&screen(6, 4, 0, b"ab\n")), (1, 2));
}

#[test]
fn vt_and_ff_follow_lnm() {
    assert_eq!(cursor(&with_lnm(b"ab\x0bc\x0c")), (2, 0));
    assert_eq!(cursor(&screen(6, 4, 0, b"ab\x0bc\x0c")), (2, 3));
}

#[test]
fn ind_and_nel_ignore_lnm_and_keep_wrapped() {
    let em = with_lnm(b"abcdefgh\x1b[1;3H\x1bD");
    assert_eq!(cursor(&em), (1, 2), "IND keeps the column");
    assert!(wrapped(&em, 1), "IND keeps the row's wrap");
    let em = with_lnm(b"abcdefgh\x1b[1;3H\x1bE");
    assert_eq!(cursor(&em), (1, 0));
    assert!(wrapped(&em, 1));
    let em = with_lnm(b"abcdefgh\x1b[1;3H\n");
    assert!(!wrapped(&em, 1), "a line feed clears it");
}

#[test]
fn csi_20_h_and_l_toggle_lnm() {
    assert_eq!(cursor(&screen(6, 4, 0, b"\x1b[20hab\n")), (1, 0));
    assert_eq!(cursor(&with_lnm(b"\x1b[20lab\n")), (1, 2));
}

#[test]
fn lnm_survives_ris_and_decstr() {
    assert_eq!(cursor(&with_lnm(b"\x1bcab\n")), (1, 0));
    assert_eq!(cursor(&with_lnm(b"\x1b[!pab\n")), (1, 0));
}

#[test]
fn decrqm_20_reports_lnm() {
    let mut em = with_lnm(b"\x1b[20$p\x1b[20l\x1b[20$p");
    assert_eq!(em.take_responses(), b"\x1b[20;1$y\x1b[20;2$y");
}
