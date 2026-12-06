//! xterm's mouse-protocol DECSET handling. The tracking level (1000 / 1002 /
//! 1003) and the encoding (1006) are orthogonal — the regression these pin is
//! the old single-enum model where enabling SGR clobbered the tracking level
//! (and vice versa).

use keepdeck_vt::{MouseEncoding, MouseTracking, VtEmulator};

use crate::support::{emulator, feed};

fn emu() -> VtEmulator {
    emulator(80, 24, 0)
}

#[test]
fn default_protocol_is_off_and_legacy() {
    let p = emu().modes().mouse;
    assert_eq!(p.tracking, MouseTracking::Off);
    assert_eq!(p.encoding, MouseEncoding::Default);
}

#[test]
fn tracking_and_encoding_compose_without_clobbering() {
    // 1000 (click tracking) then 1006 (SGR) — both must end up set. This is the
    // exact case the conflated enum broke.
    let mut e = emu();
    feed(&mut e, b"\x1b[?1000h");
    feed(&mut e, b"\x1b[?1006h");
    let p = e.modes().mouse;
    assert_eq!(p.tracking, MouseTracking::Normal);
    assert_eq!(p.encoding, MouseEncoding::Sgr);
}

#[test]
fn compose_is_order_independent() {
    // SGR first, then tracking — same result.
    let mut e = emu();
    feed(&mut e, b"\x1b[?1006h");
    feed(&mut e, b"\x1b[?1002h");
    let p = e.modes().mouse;
    assert_eq!(p.tracking, MouseTracking::ButtonEvent);
    assert_eq!(p.encoding, MouseEncoding::Sgr);
}

#[test]
fn decset_1003_tracks_any_event() {
    let mut e = emu();
    feed(&mut e, b"\x1b[?1003h");
    assert_eq!(e.modes().mouse.tracking, MouseTracking::AnyEvent);
}

#[test]
fn disabling_tracking_leaves_encoding_intact() {
    let mut e = emu();
    feed(&mut e, b"\x1b[?1000h");
    feed(&mut e, b"\x1b[?1006h");
    feed(&mut e, b"\x1b[?1000l"); // turn click tracking back off
    let p = e.modes().mouse;
    assert_eq!(p.tracking, MouseTracking::Off);
    assert_eq!(p.encoding, MouseEncoding::Sgr, "encoding must survive");
}

#[test]
fn disabling_sgr_leaves_tracking_intact() {
    let mut e = emu();
    feed(&mut e, b"\x1b[?1002h");
    feed(&mut e, b"\x1b[?1006h");
    feed(&mut e, b"\x1b[?1006l"); // back to legacy encoding
    let p = e.modes().mouse;
    assert_eq!(p.tracking, MouseTracking::ButtonEvent);
    assert_eq!(p.encoding, MouseEncoding::Default);
}

#[test]
fn resetting_any_tracking_level_turns_tracking_off() {
    // xterm's `resetModePrivate`: a reset of 9, 1000, 1002 or 1003 sets the
    // protocol to NONE, whichever level is on.
    let mut e = emu();
    feed(&mut e, b"\x1b[?1003h");
    feed(&mut e, b"\x1b[?1002l");
    assert_eq!(e.modes().mouse.tracking, MouseTracking::Off);
}
