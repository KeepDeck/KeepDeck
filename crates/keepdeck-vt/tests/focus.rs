//! Focus reports (`?1004`), as the browser terminal sends them: on a change
//! of focus while reports are on, and at once for every `?1004h`.

use crate::support::{emulator, feed};

#[test]
fn set_focused_reports_only_with_1004() {
    let mut em = emulator(4, 2, 0);
    em.set_focused(true);
    em.set_focused(false);
    assert!(em.take_responses().is_empty(), "nothing before ?1004");
    feed(&mut em, b"\x1b[?1004h");
    em.take_responses();
    em.set_focused(true);
    em.set_focused(false);
    assert_eq!(em.take_responses(), b"\x1b[I\x1b[O");
    feed(&mut em, b"\x1b[?1004l");
    em.set_focused(true);
    assert!(em.take_responses().is_empty(), "nothing after ?1004l");
}

#[test]
fn set_focused_reports_only_on_change() {
    let mut em = emulator(4, 2, 0);
    feed(&mut em, b"\x1b[?1004h");
    em.take_responses();
    em.set_focused(false);
    assert!(em.take_responses().is_empty(), "it starts unfocused");
    em.set_focused(true);
    em.set_focused(true);
    assert_eq!(em.take_responses(), b"\x1b[I");
}

#[test]
fn decset_1004_reports_current_focus_at_once() {
    let mut em = emulator(4, 2, 0);
    feed(&mut em, b"\x1b[?1004h");
    assert_eq!(em.take_responses(), b"\x1b[O");
    feed(&mut em, b"\x1b[?1004l");
    em.set_focused(true);
    feed(&mut em, b"\x1b[?1004h");
    assert_eq!(em.take_responses(), b"\x1b[I");
}

#[test]
fn repeated_decset_1004_reports_again() {
    let mut em = emulator(4, 2, 0);
    feed(&mut em, b"\x1b[?1004h\x1b[?1004h\x1b[?1004;1004h");
    assert_eq!(em.take_responses(), b"\x1b[O\x1b[O\x1b[O\x1b[O");
}

#[test]
fn focus_survives_ris() {
    let mut em = emulator(4, 2, 0);
    em.set_focused(true);
    feed(&mut em, b"\x1bc\x1b[?1004h");
    assert_eq!(em.take_responses(), b"\x1b[I");
}
