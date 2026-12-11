//! Synchronized output (DEC 2026): `process` stops right after a sequence
//! that opens an update (`?2026h`, also one already open) and right after
//! one that closes an open update (`?2026l`, DECSTR, RIS), so the caller can
//! show what stands before an update, and the update whole. It returns where
//! it stopped — `Some(n)`, also on the last byte — or `None` when nothing
//! stopped it.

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
fn process_stops_after_an_update_opens() {
    let mut em = emulator(10, 2, 0);
    let input = bytes(&[b"ab", OPEN, b"cd"]);
    let taken = em.process(&input);
    assert_eq!(taken, Some(end_of(&input, OPEN)), "right after the opening");
    assert_eq!(
        row_text(&em, 0),
        "ab",
        "what came before it is on the screen"
    );
    assert!(
        em.modes().synchronized_output,
        "a stop with the mode set is an opening"
    );

    let rest = &input[end_of(&input, OPEN)..];
    assert_eq!(em.process(rest), None, "the rest reads to its end");
    assert_eq!(row_text(&em, 0), "abcd");
}

#[test]
fn opening_again_stops_too() {
    let mut em = emulator(10, 2, 0);
    assert_eq!(em.process(OPEN), Some(OPEN.len()));
    let input = bytes(&[b"x", OPEN, b"y"]);
    assert_eq!(
        em.process(&input),
        Some(end_of(&input, OPEN)),
        "right after the second opening"
    );
    assert!(em.modes().synchronized_output);
    assert_eq!(
        em.process(OPEN),
        Some(8),
        "a stop on the last byte is told from no stop"
    );
    assert!(em.modes().synchronized_output);
}

#[test]
fn process_stops_after_synchronized_update_closes() {
    let mut em = emulator(10, 2, 0);
    let inside = b"c\x1b[4md\x1b[24m\r\x1b[4C";
    let input = bytes(&[b"ab", OPEN, inside, CLOSE, "é".as_bytes(), b"\x1b[1mf"]);
    assert_eq!(em.process(&input), Some(end_of(&input, OPEN)));
    let from = end_of(&input, OPEN);
    assert_eq!(
        em.process(&input[from..]).map(|n| from + n),
        Some(end_of(&input, CLOSE)),
        "right after the closing sequence, not after those inside the update"
    );
    assert_eq!(row_text(&em, 0), "abcd");
    assert!(
        !em.modes().synchronized_output,
        "a stop with the mode clear is a closing"
    );

    let rest = &input[end_of(&input, CLOSE)..];
    assert_eq!(em.process(rest), None, "the rest reads on from ground");
    assert_eq!(row_text(&em, 0), "abcdéf");
    assert!(em.view().row(0).cells()[5].flags().bold());
}

#[test]
fn process_consumes_everything_without_2026() {
    let mut em = emulator(10, 2, 0);
    let input = b"ab\x1b[1;2H\x1b[?2004h\x1b]2;t\x07\x1b[!pcd\x1bce";
    assert_eq!(em.process(input), None);
}

#[test]
fn ris_closing_an_open_update_stops_too() {
    let mut em = emulator(10, 2, 0);
    let input = bytes(&[OPEN, b"ab\x1bc", b"x"]);
    assert_eq!(em.process(&input), Some(OPEN.len()));
    let from = OPEN.len();
    assert_eq!(
        em.process(&input[from..]).map(|n| from + n),
        Some(end_of(&input, b"\x1bc"))
    );
    assert!(!em.modes().synchronized_output);
    assert_eq!(row_text(&em, 0), "");
}

#[test]
fn decstr_closing_an_open_update_stops() {
    let mut em = emulator(10, 2, 0);
    let input = bytes(&[OPEN, b"ab\x1b[!p", b"x"]);
    assert_eq!(em.process(&input), Some(OPEN.len()));
    let from = OPEN.len();
    assert_eq!(
        em.process(&input[from..]).map(|n| from + n),
        Some(end_of(&input, b"\x1b[!p"))
    );
    assert!(!em.modes().synchronized_output);
    assert_eq!(row_text(&em, 0), "ab");
}

#[test]
fn closing_when_none_is_open_does_not_stop() {
    let mut em = emulator(10, 2, 0);
    let input = bytes(&[b"a", CLOSE, b"b\x1b[!pc\x1bcd"]);
    assert_eq!(em.process(&input), None);
}

#[test]
fn end_synchronized_update_closes_the_update() {
    let mut em: VtEmulator = emulator(10, 2, 0);
    assert_eq!(em.process(OPEN), Some(OPEN.len()));
    assert_eq!(em.process(b"a"), None);
    em.end_synchronized_update();
    assert!(!em.modes().synchronized_output);
    let input = bytes(&[CLOSE, b"b"]);
    assert_eq!(em.process(&input), None, "nothing left open to close");
    em.end_synchronized_update();
    assert!(!em.modes().synchronized_output, "nothing when none is open");
}

#[test]
fn mode_is_open_between_h_and_l() {
    let mut em = emulator(10, 2, 0);
    assert!(!em.modes().synchronized_output);
    assert_eq!(em.process(OPEN), Some(OPEN.len()));
    assert!(em.modes().synchronized_output);
    assert_eq!(em.process(OPEN), Some(OPEN.len()), "opening again stops");
    assert!(em.modes().synchronized_output);
    assert_eq!(em.process(CLOSE), Some(CLOSE.len()));
    assert!(!em.modes().synchronized_output);
}
