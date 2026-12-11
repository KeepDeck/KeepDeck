use keepdeck_vt::{Key, KeyPress, Modes, Mods};

use super::{
    entry, key_bytes, navigation, route, writes, Dropped, Entry, Input, Page, Press, PressKey,
    Route, Writer,
};
use crate::domain::gesture::CssPoint;
use crate::domain::layout::ViewId;
use crate::domain::pointer::{Action, Button, Pointer};

#[path = "../../../../../keepdeck-vt/tests/conformance/keys_rows.rs"]
mod keys_rows;

const KEYS: &str = include_str!("../../../../../keepdeck-vt/tests/conformance/keys.json");
const V: ViewId = ViewId(1);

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
    let json = KEYS;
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

#[test]
fn every_press_the_page_reads_off_the_keyboard_is_the_key_keepdeck_vt_encodes() {
    let fixture = keys_rows::fixture_rows(KEYS);
    let rows = keys_rows::rows(KEYS, "today");
    assert!(rows.len() > 2_500, "the table was read");
    for (row, read) in fixture.iter().zip(rows) {
        let press: Press = serde_json::from_value(row["press"].clone())
            .unwrap_or_else(|error| panic!("{}: {error}", read.place));
        assert_eq!(KeyPress::from(&press), read.press, "{}", read.place);
    }
}

/// A press of `key` with Shift held or not, nothing else.
fn press(key: PressKey, shift: bool) -> Press {
    Press {
        key,
        code: None,
        value: None,
        char: None,
        text: None,
        shift,
        alt: false,
        ctrl: false,
        meta: false,
    }
}

#[test]
fn shift_page_up_and_down_page_the_view_and_every_other_key_goes_to_the_program() {
    let key = |key, shift| {
        route(Input::Key {
            view: V,
            press: press(key, shift),
        })
    };
    assert_eq!(
        key(PressKey::PageUp, true),
        Route::Page {
            view: V,
            toward: Page::Up
        }
    );
    assert_eq!(
        key(PressKey::PageDown, true),
        Route::Page {
            view: V,
            toward: Page::Down
        }
    );
    for (pressed, shift) in [
        (PressKey::PageUp, false),
        (PressKey::PageDown, false),
        (PressKey::Up, true),
    ] {
        let sent = Input::Key {
            view: V,
            press: press(pressed, shift),
        };
        assert_eq!(key(pressed, shift), Route::Program(sent));
    }
    let typed = Input::Text {
        text: "x".into(),
        submit: false,
        by: Writer::Person,
        view: Some(V),
    };
    assert_eq!(route(typed.clone()), Route::Program(typed));
    assert_eq!(
        route(Input::Pasteboard { view: Some(V) }),
        Route::Pasteboard { view: Some(V) }
    );
    let compose = Input::Compose {
        view: V,
        text: "に".into(),
    };
    assert_eq!(
        route(compose),
        Route::Compose {
            view: V,
            text: "に".into()
        }
    );
    let focus = Input::Focus { view: V, on: true };
    assert_eq!(route(focus), Route::Focus { view: V, on: true });
}

fn typed(text: &str, submit: bool) -> Input {
    Input::Text {
        text: text.to_string(),
        submit,
        by: Writer::Deck,
        view: None,
    }
}

#[test]
fn typed_text_is_written_raw_its_line_breaks_lf_and_submit_enter_after() {
    assert_eq!(
        writes(&typed("a\r\nb\rc\nd\x1b[2J", false), bracketed(true)),
        [b"a\nb\nc\nd\x1b[2J".to_vec()],
        "never bracketed, never CR"
    );
    assert_eq!(
        writes(&typed("ls", true), bracketed(false)),
        [b"ls".to_vec(), b"\r".to_vec()]
    );
    assert_eq!(writes(&typed("", true), bracketed(false)), [b"\r".to_vec()]);
    assert!(writes(&typed("", false), bracketed(false)).is_empty());
}

fn dropped(paths: &[(&str, bool)]) -> Input {
    Input::Drop {
        paths: paths
            .iter()
            .map(|&(path, image)| Dropped {
                path: path.into(),
                image,
            })
            .collect(),
    }
}

#[test]
fn a_dropped_images_path_is_bracketed_always_and_others_raw_space_joined() {
    let shot = dropped(&[("/tmp/a b.png", true), ("/src/main.rs", false)]);
    for asked in [false, true] {
        assert_eq!(
            writes(&shot, bracketed(asked)),
            [b"\x1b[200~/tmp/a b.png\x1b[201~ /src/main.rs".to_vec()],
            "bracketed paste asked: {asked}"
        );
    }
    assert!(writes(&dropped(&[]), bracketed(false)).is_empty());
}

#[test]
fn what_only_a_view_or_the_pasteboard_hears_writes_nothing() {
    for input in [
        Input::Compose {
            view: V,
            text: "x".into(),
        },
        Input::Focus { view: V, on: true },
        Input::Pasteboard { view: Some(V) },
    ] {
        assert!(writes(&input, bracketed(false)).is_empty(), "{input:?}");
    }
}

#[test]
fn written_input_tells_a_key_that_only_moved_from_text_whoever_wrote_it() {
    let key = |key| Input::Key {
        view: V,
        press: press(key, false),
    };
    let modes = bracketed(false);
    let entered = |input: Input| entry(&input, &writes(&input, modes));
    assert_eq!(
        entered(key(PressKey::Up)),
        Some(Entry::Key { navigation: true })
    );
    assert_eq!(
        entered(key(PressKey::Enter)),
        Some(Entry::Key { navigation: false })
    );
    assert_eq!(entered(paste("ls", true)), Some(Entry::Text));
    let person = Input::Text {
        text: "ls".into(),
        submit: false,
        by: Writer::Person,
        view: Some(V),
    };
    assert_eq!(entered(person), Some(Entry::Text));
    assert_eq!(entered(dropped(&[("/a", false)])), Some(Entry::Text));
    assert_eq!(
        entered(typed("ls", true)),
        Some(Entry::Text),
        "the deck's, its submit no key"
    );
    assert_eq!(entered(paste("", false)), None, "nothing written");
    let unsent = Input::Key {
        view: V,
        press: Press {
            meta: true,
            ..press(PressKey::Char, false)
        },
    };
    assert_eq!(entered(unsent), None, "a key that sends nothing");
}

#[test]
fn a_key_only_moves_when_its_bytes_are_one_whole_moving_key() {
    for moving in [
        "\x1b[A",
        "\x1b[B",
        "\x1b[C",
        "\x1b[D",
        "\x1bOA",
        "\x1bOB",
        "\x1bOC",
        "\x1bOD",
        "\x1b[1;5A",
        "\x1b[1;2B",
        "\x1b[H",
        "\x1b[F",
        "\x1bOH",
        "\x1bOF",
        "\x1b[5~",
        "\x1b[6~",
        "\x1b[5;5~",
        "\x1bb",
        "\x1bf",
        "\t",
        "\x1b[Z",
    ] {
        assert!(navigation(moving.as_bytes()), "{moving:?}");
    }
    for other in [
        "\r",
        "\n",
        "y",
        "p",
        "n",
        "1",
        " ",
        "\x1b",
        "\x1b[2~",
        "\x1b[3~",
        "\x1b[15~",
        "\x1b[24~",
        "\x1b[5;~",
        "\x1b[B\r",
        "\x1b[B\x1b[B",
        "x\x1b[A",
        "",
    ] {
        assert!(!navigation(other.as_bytes()), "{other:?}");
    }
}

#[test]
fn a_press_reads_as_the_page_writes_it_its_absent_fields_none() {
    let input: Input = serde_json::from_str(
        r#"{"kind":"key","view":1,"press":{"key":"Enter","shift":true,"alt":false,"ctrl":false,"meta":false}}"#,
    )
    .expect("a key");
    assert_eq!(
        input,
        Input::Key {
            view: V,
            press: press(PressKey::Enter, true)
        }
    );
    assert_eq!(
        writes(&input, bracketed(false)),
        [b"\x1b[13;2u".to_vec()],
        "Shift+Enter"
    );
}

#[test]
fn the_pointer_reads_as_the_page_writes_it_and_goes_to_its_view_writing_nothing() {
    let input: Input = serde_json::from_str(
        r#"{"kind":"pointer","view":1,"pointer":{"at":{"x":10.5,"y":-3},"button":"left","action":"down","clicks":2,"mods":{"shift":false,"alt":true,"ctrl":false,"meta":true}}}"#,
    )
    .expect("a pointer");
    let pointer = Pointer {
        at: CssPoint { x: 10.5, y: -3.0 },
        button: Button::Left,
        action: Action::Down,
        clicks: 2,
        mods: Mods {
            shift: false,
            alt: true,
            ctrl: false,
            meta: true,
        },
    };
    assert_eq!(input, Input::Pointer { view: V, pointer });
    assert_eq!(route(input.clone()), Route::Pointer { view: V, pointer });
    assert!(writes(&input, bracketed(false)).is_empty());
    assert_eq!(entry(&input, &[b"x".to_vec()]), None, "no entry of its own");
}

#[test]
fn input_names_the_view_the_person_wrote_it_through() {
    let pressed = Input::Key {
        view: V,
        press: press(PressKey::Enter, false),
    };
    assert_eq!(pressed.view(), Some(V));
    let typed = |view| Input::Text {
        text: "x".into(),
        submit: false,
        by: Writer::Person,
        view,
    };
    assert_eq!(typed(Some(V)).view(), Some(V));
    assert_eq!(typed(None).view(), None, "the deck types through no view");
    assert_eq!(Input::Pasteboard { view: Some(V) }.view(), Some(V));
    assert_eq!(Input::Pasteboard { view: None }.view(), None);
    for through_none in [
        paste("x", false),
        dropped(&[("/a", false)]),
        Input::Compose {
            view: V,
            text: "x".into(),
        },
        Input::Focus { view: V, on: true },
    ] {
        assert_eq!(through_none.view(), None, "{through_none:?}");
    }
}

#[test]
fn input_names_every_view_the_person_gives_it_through() {
    let typed = |view| Input::Text {
        text: "x".into(),
        submit: false,
        by: Writer::Person,
        view,
    };
    let pointer = Pointer {
        at: CssPoint { x: 1.0, y: 1.0 },
        button: Button::Left,
        action: Action::Down,
        clicks: 1,
        mods: Mods::default(),
    };
    for through in [
        Input::Key {
            view: V,
            press: press(PressKey::Enter, false),
        },
        typed(Some(V)),
        Input::Compose {
            view: V,
            text: "x".into(),
        },
        Input::Focus { view: V, on: false },
        Input::Pasteboard { view: Some(V) },
        Input::Pointer { view: V, pointer },
    ] {
        assert_eq!(through.named(), Some(V), "{through:?}");
    }
    for through_none in [
        paste("x", false),
        dropped(&[("/a", false)]),
        typed(None),
        Input::Pasteboard { view: None },
    ] {
        assert_eq!(through_none.named(), None, "{through_none:?}");
    }
}

#[test]
fn text_and_a_paste_of_the_pasteboard_written_before_their_view_read() {
    let typed: Input =
        serde_json::from_str(r#"{"kind":"text","text":"ls","submit":false,"by":"deck"}"#)
            .expect("typed text");
    assert_eq!(typed.view(), None);
    let pasted: Input = serde_json::from_str(r#"{"kind":"pasteboard"}"#).expect("a paste");
    assert_eq!(pasted, Input::Pasteboard { view: None });
    let typed: Input = serde_json::from_str(
        r#"{"kind":"text","text":"ls","submit":false,"by":"person","view":3}"#,
    )
    .expect("typed in a view");
    assert_eq!(typed.view(), Some(ViewId(3)));
    let pasted: Input =
        serde_json::from_str(r#"{"kind":"pasteboard","view":3}"#).expect("pasted in a view");
    assert_eq!(pasted.view(), Some(ViewId(3)));
}
