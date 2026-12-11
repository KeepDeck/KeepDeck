//! Tab stops (`Buffer.setupTabStops`, `nextStop`, `prevStop`).

use crate::support::{cursor, feed, screen};

#[test]
fn default_stops_every_8() {
    assert_eq!(cursor(&screen(20, 2, 0, b"\t")), (0, 8));
    assert_eq!(
        cursor(&screen(20, 2, 0, b"\t\t\t")),
        (0, 19),
        "the last column at most"
    );
}

#[test]
fn hts_sets_a_stop() {
    let em = screen(20, 2, 0, b"\x1b[4G\x1bH\x1b[1G\t");
    assert_eq!(cursor(&em), (0, 3));
    let em = screen(20, 2, 0, "\x1b[5G\u{88}\x1b[1G\t".as_bytes());
    assert_eq!(cursor(&em), (0, 4), "C1 HTS");
}

#[test]
fn tbc_clears_one_and_all() {
    assert_eq!(
        cursor(&screen(20, 2, 0, b"\x1b[9G\x1b[g\x1b[1G\t")),
        (0, 16)
    );
    assert_eq!(cursor(&screen(20, 2, 0, b"\x1b[3g\t")), (0, 19));
}

#[test]
fn cht_and_cbt_move_by_stops() {
    let mut em = screen(30, 2, 0, b"\x1b[2I");
    assert_eq!(cursor(&em), (0, 16));
    feed(&mut em, b"\x1b[Z");
    assert_eq!(cursor(&em), (0, 8));
    feed(&mut em, b"\x1b[9Z");
    assert_eq!(cursor(&em), (0, 0));
}

#[test]
fn resize_after_tbc_all_restores_default_stops() {
    let mut em = screen(20, 2, 0, b"\x1b[3g");
    em.resize(24, 2);
    feed(&mut em, b"\x1b[1G\t");
    assert_eq!(cursor(&em), (0, 8));
}

#[test]
fn resize_continues_from_last_custom_stop() {
    let mut em = screen(20, 2, 0, b"\x1b[3g\x1b[4G\x1bH");
    em.resize(30, 2);
    feed(&mut em, b"\x1b[1G\t\t\t");
    assert_eq!(cursor(&em), (0, 19), "stops at 3, 11 and 19");
}

#[test]
fn stop_beyond_width_survives_shrink_and_grow() {
    let mut em = screen(20, 2, 0, b"\x1b[3g\x1b[13G\x1bH");
    em.resize(10, 2);
    em.resize(20, 2);
    // The shrink also set stops from 0 (`setupTabStops(10)`); 12 is still one.
    feed(&mut em, b"\x1b[10G\t");
    assert_eq!(cursor(&em), (0, 12));
}
