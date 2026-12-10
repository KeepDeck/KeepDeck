//! The modes a program sets that the caller encodes input and draws by
//! (`modes()`), as xterm's `setModePrivate` and `resetModePrivate` set them.
//! The mouse's tracking level and its encoding are set apart.

use keepdeck_vt::{MouseEncoding, MouseTracking, VtEmulator};

use crate::support::{emulator, feed};

fn emu() -> VtEmulator {
    emulator(80, 24, 0)
}

fn after(bytes: &[u8]) -> VtEmulator {
    let mut em = emu();
    feed(&mut em, bytes);
    em
}

#[test]
fn decckm_sets_cursor_keys_app() {
    assert!(!emu().modes().cursor_keys_app);
    assert!(after(b"\x1b[?1h").modes().cursor_keys_app);
    assert!(!after(b"\x1b[?1h\x1b[?1l").modes().cursor_keys_app);
}

#[test]
fn bracketed_paste_2004() {
    assert!(!emu().modes().bracketed_paste);
    assert!(after(b"\x1b[?2004h").modes().bracketed_paste);
    assert!(!after(b"\x1b[?2004h\x1b[?2004l").modes().bracketed_paste);
}

#[test]
fn focus_reporting_1004() {
    assert!(!emu().modes().focus_reporting);
    assert!(after(b"\x1b[?1004h").modes().focus_reporting);
    assert!(!after(b"\x1b[?1004h\x1b[?1004l").modes().focus_reporting);
}

#[test]
fn alt_screen_flag_follows_47_1047_1049() {
    for mode in ["47", "1047", "1049"] {
        let set = format!("\x1b[?{mode}h");
        let reset = format!("\x1b[?{mode}l");
        let mut em = emu();
        feed(&mut em, set.as_bytes());
        assert!(em.modes().alt_screen, "{mode}");
        feed(&mut em, reset.as_bytes());
        assert!(!em.modes().alt_screen, "{mode}");
    }
}

#[test]
fn default_protocol_is_off_and_default_encoding() {
    let p = emu().modes().mouse;
    assert_eq!(p.tracking, MouseTracking::Off);
    assert_eq!(p.encoding, MouseEncoding::Default);
}

#[test]
fn mouse_tracking_levels_9_1000_1002_1003() {
    let cases = [
        (&b"\x1b[?9h"[..], MouseTracking::X10),
        (b"\x1b[?1000h", MouseTracking::Normal),
        (b"\x1b[?1002h", MouseTracking::ButtonEvent),
        (b"\x1b[?1003h", MouseTracking::AnyEvent),
        (b"\x1b[?1003h\x1b[?9h", MouseTracking::X10),
    ];
    for (bytes, tracking) in cases {
        assert_eq!(after(bytes).modes().mouse.tracking, tracking, "{bytes:?}");
    }
}

#[test]
fn resetting_any_tracking_level_turns_tracking_off() {
    // xterm's `resetModePrivate`: a reset of 9, 1000, 1002 or 1003 sets the
    // protocol to NONE, whichever level is on.
    for reset in ["9", "1000", "1002", "1003"] {
        let bytes = format!("\x1b[?1003h\x1b[?{reset}l");
        assert_eq!(
            after(bytes.as_bytes()).modes().mouse.tracking,
            MouseTracking::Off,
            "{reset}"
        );
    }
}

#[test]
fn encodings_1006_1016() {
    assert_eq!(
        after(b"\x1b[?1006h").modes().mouse.encoding,
        MouseEncoding::Sgr
    );
    assert_eq!(
        after(b"\x1b[?1016h").modes().mouse.encoding,
        MouseEncoding::SgrPixels
    );
    assert_eq!(
        after(b"\x1b[?1016h\x1b[?1006l").modes().mouse.encoding,
        MouseEncoding::Default,
        "either reset goes back to the default"
    );
}

#[test]
fn modes_1005_and_1015_are_ignored() {
    let em = after(b"\x1b[?1006h\x1b[?1005h\x1b[?1015h\x1b[?1005l\x1b[?1015l");
    assert_eq!(em.modes().mouse.encoding, MouseEncoding::Sgr);
}

#[test]
fn tracking_and_encoding_compose() {
    // Either order, and a reset of one leaves the other.
    for bytes in [&b"\x1b[?1000h\x1b[?1006h"[..], b"\x1b[?1006h\x1b[?1000h"] {
        let p = after(bytes).modes().mouse;
        assert_eq!(
            (p.tracking, p.encoding),
            (MouseTracking::Normal, MouseEncoding::Sgr)
        );
    }
    let p = after(b"\x1b[?1002h\x1b[?1006h\x1b[?1000l").modes().mouse;
    assert_eq!(
        (p.tracking, p.encoding),
        (MouseTracking::Off, MouseEncoding::Sgr)
    );
    let p = after(b"\x1b[?1002h\x1b[?1006h\x1b[?1006l").modes().mouse;
    assert_eq!(
        (p.tracking, p.encoding),
        (MouseTracking::ButtonEvent, MouseEncoding::Default)
    );
}

#[test]
fn the_program_hears_the_mouse_only_in_sgr() {
    let cases = [
        (&b"\x1b[?1000h"[..], MouseTracking::Off),
        (b"\x1b[?1003h\x1b[?1006h", MouseTracking::AnyEvent),
        (b"\x1b[?9h\x1b[?1016h", MouseTracking::X10),
        (b"\x1b[?1002h\x1b[?1006h\x1b[?1006l", MouseTracking::Off),
    ];
    for (bytes, heard) in cases {
        assert_eq!(after(bytes).modes().mouse.reported(), heard, "{bytes:?}");
    }
}

#[test]
fn ris_resets_the_modes_and_the_mouse() {
    let em = after(b"\x1b[?1h\x1b[?2004h\x1b[?1004h\x1b[?1003h\x1b[?1006h\x1bc");
    let modes = em.modes();
    assert!(!modes.cursor_keys_app && !modes.bracketed_paste && !modes.focus_reporting);
    assert_eq!(modes.mouse, Default::default());
}
