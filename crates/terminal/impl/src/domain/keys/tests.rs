use keepdeck_vt::{Key, KeyPress, Modes, Mods};

use super::{key_bytes, writes, Input, Writer};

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

fn paste(text: &str, submit: bool) -> Input {
    Input::Paste {
        text: text.to_string(),
        submit,
        by: Writer::Person,
    }
}

/// The modes with bracketed paste (`?2004`) set or not.
fn bracketed(on: bool) -> Modes {
    Modes {
        bracketed_paste: on,
        ..Modes::default()
    }
}

#[test]
fn a_paste_is_bracketed_only_when_the_program_asked() {
    assert_eq!(
        writes(&paste("ls", false), bracketed(true)),
        [b"\x1b[200~ls\x1b[201~".to_vec()]
    );
    assert_eq!(
        writes(&paste("ls", false), bracketed(false)),
        [b"ls".to_vec()]
    );
}

#[test]
fn a_paste_is_one_write_its_line_breaks_cr_and_nothing_else_filtered() {
    assert_eq!(
        writes(&paste("a\nb\r\nc\x1b[2J", false), bracketed(false)),
        [b"a\rb\rc\x1b[2J".to_vec()]
    );
}

#[test]
fn submit_is_enter_as_a_write_of_its_own_after_the_paste() {
    assert_eq!(
        writes(&paste("a\nb", true), bracketed(true)),
        [b"\x1b[200~a\rb\x1b[201~".to_vec(), b"\r".to_vec()]
    );
}

#[test]
fn an_empty_paste_writes_nothing_and_submit_still_sends_enter() {
    assert!(writes(&paste("", false), bracketed(true)).is_empty());
    assert_eq!(writes(&paste("", true), bracketed(true)), [b"\r".to_vec()]);
}

#[test]
fn a_paste_reads_as_the_page_writes_it() {
    let input: Input =
        serde_json::from_str(r#"{"kind":"paste","text":"ls","submit":true,"by":"deck"}"#)
            .expect("a paste");
    assert_eq!(
        input,
        Input::Paste {
            text: "ls".into(),
            submit: true,
            by: Writer::Deck,
        }
    );
    assert_eq!(input.writer(), Writer::Deck);
}

#[test]
fn a_paste_written_before_its_writer_was_said_is_the_persons() {
    let input: Input =
        serde_json::from_str(r#"{"kind":"paste","text":"ls","submit":true}"#).expect("a paste");
    assert_eq!(input, paste("ls", true));
    assert_eq!(input.writer(), Writer::Person);
}
