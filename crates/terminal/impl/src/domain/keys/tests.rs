use keepdeck_vt::{Key, KeyPress, Modes, Mods};

use super::key_bytes;

#[path = "../../../../../keepdeck-vt/tests/conformance/keys_rows.rs"]
mod keys_rows;

fn modes(cursor_keys_app: bool) -> Modes {
    Modes {
        cursor_keys_app,
        ..Modes::default()
    }
}

fn enter(mods: Mods) -> KeyPress {
    KeyPress {
        key: Key::Enter,
        mods,
    }
}

#[test]
fn keys_match_today_keepdeck() {
    let json = include_str!("../../../../../keepdeck-vt/tests/conformance/keys.json");
    let rows = keys_rows::rows(json, "today");
    let xterm = keys_rows::rows(json, "xterm");
    assert!(rows.len() > 2_500, "the table was read");
    for (row, xterm) in rows.into_iter().zip(xterm) {
        let keys_rows::KeyRow {
            place,
            press,
            decckm,
            sends: today,
        } = row;
        assert_eq!(
            key_bytes(&press, modes(decckm)),
            today,
            "{place}: {press:?}"
        );
        if today != xterm.sends {
            assert_eq!(
                press,
                enter(Mods {
                    shift: true,
                    ..Mods::default()
                }),
                "only Shift+Enter is KeepDeck's own: {place}"
            );
        }
    }
}

#[test]
fn shift_enter_sends_csi_13_2u() {
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    assert_eq!(
        key_bytes(&enter(shift), modes(false)),
        Some(b"\x1b[13;2u".to_vec())
    );
    assert_eq!(
        key_bytes(&enter(Mods::default()), modes(false)),
        Some(b"\r".to_vec())
    );
}

#[test]
fn shift_alt_enter_is_xterm() {
    let shift_alt = Mods {
        shift: true,
        alt: true,
        ..Mods::default()
    };
    assert_eq!(
        key_bytes(&enter(shift_alt), modes(false)),
        Some(b"\x1b\r".to_vec())
    );
    for other in [
        Mods {
            ctrl: true,
            ..Mods::default()
        },
        Mods {
            meta: true,
            ..Mods::default()
        },
    ] {
        let held = Mods {
            shift: true,
            ..other
        };
        assert_eq!(
            key_bytes(&enter(held), modes(false)),
            Some(b"\r".to_vec()),
            "{held:?}"
        );
    }
}
