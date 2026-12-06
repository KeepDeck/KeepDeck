//! The G0–G3 character sets and GL (`Charsets.ts`, `CharsetService`).

use crate::support::{row_text, screen};

fn printed(bytes: &[u8]) -> String {
    row_text(&screen(20, 2, 0, bytes), 0)
}

#[test]
fn dec_special_graphics_draws_line_drawing() {
    assert_eq!(printed(b"\x1b(0lqk\x1b(Bq"), "┌─┐q");
}

#[test]
fn so_si_switch_g1_g0() {
    assert_eq!(printed(b"\x1b)0q\x0eq\x0fq"), "q─q");
}

#[test]
fn ls2_ls3_and_right_shifts() {
    assert_eq!(
        printed(b"\x1b*0\x1b+Aq\x1bnq\x1bo#\x1b|#\x1b}q\x1b~q"),
        "q─££─q"
    );
}

#[test]
fn decset_2_resets_charsets() {
    assert_eq!(printed(b"\x1b(0q\x1b[?2hq\x1b(0\x1b[?2lq"), "─q─");
}

#[test]
fn esc_percent_selects_default_charset() {
    assert_eq!(printed(b"\x1b)0\x0eq\x1b%Gq\x1b(0q\x1b%@q"), "─q─q");
}

#[test]
fn esc_slash_designation_is_ignored() {
    assert_eq!(printed(b"\x1b/Aq"), "q");
    assert_eq!(printed(b"\x1b(0\x1b/Bq"), "─");
}

#[test]
fn unknown_designation_final_is_ignored() {
    assert_eq!(printed(b"\x1b(0\x1b(Xq"), "─");
}

#[test]
fn dutch_ij_prints_its_first_unit() {
    assert_eq!(printed(b"\x1b(4["), "i");
}

#[test]
fn charset_maps_only_below_127() {
    assert_eq!(printed("\x1b(Aé#".as_bytes()), "é£");
}

#[test]
fn ris_resets_charsets() {
    assert_eq!(printed(b"\x1b(0\x1bcq"), "q");
}

#[test]
fn decsc_saves_charset() {
    assert_eq!(printed(b"\x1b(0\x1b7\x1b(B\x1b8q"), "─");
}
