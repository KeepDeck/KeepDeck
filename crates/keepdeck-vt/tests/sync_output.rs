//! Synchronized output (DEC 2026): `process` stops right after the sequence
//! that closes an open update, so the caller can show the update whole.

use keepdeck_vt::VtEmulator;

use crate::support::{emulator, row_text};

const OPEN: &[u8] = b"\x1b[?2026h";
const CLOSE: &[u8] = b"\x1b[?2026l";

fn bytes(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// Where `part` ends in `bytes`.
fn end_of(bytes: &[u8], part: &[u8]) -> usize {
    let at = bytes
        .windows(part.len())
        .position(|w| w == part)
        .expect("the part is there");
    at + part.len()
}

#[test]
fn process_stops_after_synchronized_update_closes() {
    let mut em = emulator(10, 2, 0);
    let inside = b"c\x1b[4md\x1b[24m\r\x1b[4C";
    let input = bytes(&[b"ab", OPEN, inside, CLOSE, "é".as_bytes(), b"\x1b[1mf"]);
    let taken = em.process(&input);
    assert_eq!(
        taken,
        end_of(&input, CLOSE),
        "right after the closing sequence, not after those inside the update"
    );
    assert_eq!(row_text(&em, 0), "abcd");
    assert!(!em.modes().synchronized_output);

    let rest = &input[taken..];
    assert_eq!(
        em.process(rest),
        rest.len(),
        "the rest reads on from ground"
    );
    assert_eq!(row_text(&em, 0), "abcdéf");
    assert!(em.view().row(0).cells()[5].flags().bold());
}

#[test]
fn process_consumes_everything_without_2026() {
    let mut em = emulator(10, 2, 0);
    let input = b"ab\x1b[1;2H\x1b[?2004h\x1b]2;t\x07\x1b[!pcd\x1bce";
    assert_eq!(em.process(input), input.len());
}

#[test]
fn ris_closing_an_open_update_stops_too() {
    let mut em = emulator(10, 2, 0);
    let input = bytes(&[OPEN, b"ab\x1bc", b"x"]);
    assert_eq!(em.process(&input), end_of(&input, b"\x1bc"));
    assert!(!em.modes().synchronized_output);
    assert_eq!(row_text(&em, 0), "");
}

#[test]
fn decstr_closing_an_open_update_stops() {
    let mut em = emulator(10, 2, 0);
    let input = bytes(&[OPEN, b"ab\x1b[!p", b"x"]);
    assert_eq!(em.process(&input), end_of(&input, b"\x1b[!p"));
    assert!(!em.modes().synchronized_output);
    assert_eq!(row_text(&em, 0), "ab");
}

#[test]
fn closing_when_none_is_open_does_not_stop() {
    let mut em = emulator(10, 2, 0);
    let input = bytes(&[b"a", CLOSE, b"b\x1b[!pc\x1bcd"]);
    assert_eq!(em.process(&input), input.len());
}

#[test]
fn end_synchronized_update_closes_the_update() {
    let mut em: VtEmulator = emulator(10, 2, 0);
    let input = bytes(&[OPEN, b"a"]);
    assert_eq!(em.process(&input), input.len());
    em.end_synchronized_update();
    assert!(!em.modes().synchronized_output);
    let input = bytes(&[CLOSE, b"b"]);
    assert_eq!(
        em.process(&input),
        input.len(),
        "nothing left open to close"
    );
    em.end_synchronized_update();
    assert!(!em.modes().synchronized_output, "nothing when none is open");
}

#[test]
fn mode_is_open_between_h_and_l() {
    let mut em = emulator(10, 2, 0);
    assert!(!em.modes().synchronized_output);
    assert_eq!(em.process(OPEN), OPEN.len());
    assert!(em.modes().synchronized_output);
    assert_eq!(em.process(OPEN), OPEN.len(), "opening again does not stop");
    assert!(em.modes().synchronized_output);
    assert_eq!(em.process(CLOSE), CLOSE.len());
    assert!(!em.modes().synchronized_output);
}
