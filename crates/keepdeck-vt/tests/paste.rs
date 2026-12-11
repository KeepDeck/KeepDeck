//! Pastes, as xterm 5.5 sends them.

use keepdeck_vt::encode_paste;

use crate::support::{bytes, fixture_rows, flag, text};

#[test]
fn crlf_and_lf_become_cr() {
    assert_eq!(encode_paste("one\r\ntwo\nthree", false), b"one\rtwo\rthree");
}

#[test]
fn bracketed_wraps_once() {
    assert_eq!(encode_paste("a\nb", true), b"\x1b[200~a\rb\x1b[201~");
}

#[test]
fn lone_cr_is_kept() {
    assert_eq!(encode_paste("a\rb\r", true), b"\x1b[200~a\rb\r\x1b[201~");
}

#[test]
fn paste_matches_xterm() {
    let rows = fixture_rows(include_str!("conformance/paste.json"));
    assert!(rows.len() >= 20, "the corpus was read");
    for row in rows {
        let sent = encode_paste(text(&row["text"]), flag(&row["bracketed"]));
        assert_eq!(Some(sent), bytes(&row["bytes"]), "{row}");
    }
}
