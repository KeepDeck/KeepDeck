use super::encode_key;
use crate::{CharKey, Key, KeyPress, Mods};

const NONE: Mods = Mods {
    shift: false,
    alt: false,
    ctrl: false,
    meta: false,
};
const SHIFT: Mods = Mods {
    shift: true,
    ..NONE
};
const ALT: Mods = Mods { alt: true, ..NONE };
const CTRL: Mods = Mods { ctrl: true, ..NONE };
const META: Mods = Mods { meta: true, ..NONE };

fn press(key: Key, mods: Mods) -> Option<Vec<u8>> {
    encode_key(&KeyPress { key, mods }, false)
}

/// A character key on ABC: its class, its DOM key and its keypress text.
fn char_key(code: CharKey, key: char, text: char) -> Key {
    Key::Char {
        code,
        key: Some(key),
        text: Some(text),
    }
}

fn bytes(text: &str) -> Option<Vec<u8>> {
    Some(text.as_bytes().to_vec())
}

#[test]
fn plain_character_sends_its_text() {
    assert_eq!(
        press(char_key(CharKey::Letter(b'A'), 'a', 'a'), NONE),
        bytes("a")
    );
    assert_eq!(
        press(char_key(CharKey::Letter(b'A'), 'A', 'A'), SHIFT),
        bytes("A")
    );
    assert_eq!(press(char_key(CharKey::Space, ' ', ' '), NONE), bytes(" "));
    assert_eq!(press(char_key(CharKey::Other, 'ф', 'ф'), NONE), bytes("ф"));
}

#[test]
fn mac_alt_letter_sends_option_character() {
    // Option+e is a dead key (excluded); Option+s types ß, Option+Shift+k .
    assert_eq!(
        press(char_key(CharKey::Letter(b'S'), 'ß', 'ß'), ALT),
        bytes("ß")
    );
    let shift_alt = Mods { shift: true, ..ALT };
    assert_eq!(
        press(
            char_key(CharKey::Letter(b'K'), '\u{F8FF}', '\u{F8FF}'),
            shift_alt
        ),
        bytes("\u{F8FF}")
    );
    assert_eq!(
        press(char_key(CharKey::Space, '\u{A0}', '\u{A0}'), ALT),
        bytes("\u{A0}")
    );
}

#[test]
fn mac_alt_left_is_esc_b() {
    assert_eq!(press(Key::Left, ALT), bytes("\x1bb"));
    assert_eq!(press(Key::Right, ALT), bytes("\x1bf"));
    assert_eq!(
        press(Key::Up, ALT),
        bytes("\x1b[1;3A"),
        "only left and right"
    );
    let shift_alt = Mods { shift: true, ..ALT };
    assert_eq!(press(Key::Left, shift_alt), bytes("\x1b[1;4D"));
}

#[test]
fn alt_enter_is_esc_cr() {
    assert_eq!(press(Key::Enter, ALT), bytes("\x1b\r"));
    assert_eq!(press(Key::Enter, NONE), bytes("\r"));
    assert_eq!(press(Key::Escape, ALT), bytes("\x1b\x1b"));
    assert_eq!(press(Key::Backspace, ALT), bytes("\x1b\x7f"));
    assert_eq!(press(Key::Backspace, CTRL), bytes("\x08"));
}

#[test]
fn shift_tab_is_csi_z() {
    assert_eq!(press(Key::Tab, SHIFT), bytes("\x1b[Z"));
    assert_eq!(press(Key::Tab, NONE), bytes("\t"));
}

#[test]
fn ctrl_letter_by_keycode_not_text() {
    // Russian – PC: the key at US C types с; its keyCode is still 67.
    let russian_c = char_key(CharKey::Letter(b'C'), 'с', 'с');
    assert_eq!(press(russian_c, CTRL), bytes("\x03"));
    assert_eq!(press(char_key(CharKey::Space, ' ', ' '), CTRL), bytes("\0"));
    assert_eq!(
        press(char_key(CharKey::BracketLeft, '[', '['), CTRL),
        bytes("\x1b")
    );
    assert_eq!(
        press(char_key(CharKey::Backslash, '\\', '\\'), CTRL),
        bytes("\x1c")
    );
    assert_eq!(
        press(char_key(CharKey::BracketRight, ']', ']'), CTRL),
        bytes("\x1d")
    );
    assert_eq!(press(char_key(CharKey::Other, ';', ';'), CTRL), None);
}

#[test]
fn ctrl_3_to_7_and_8() {
    let digit = |d: u8| {
        char_key(
            CharKey::Digit(d),
            char::from(b'0' + d),
            char::from(b'0' + d),
        )
    };
    let sent: Vec<_> = (2..=9).map(|d| press(digit(d), CTRL)).collect();
    assert_eq!(
        sent,
        [
            None,
            bytes("\x1b"),
            bytes("\x1c"),
            bytes("\x1d"),
            bytes("\x1e"),
            bytes("\x1f"),
            bytes("\x7f"),
            None
        ]
    );
}

#[test]
fn ctrl_shift_minus_is_us() {
    let ctrl_shift = Mods {
        shift: true,
        ..CTRL
    };
    // With Ctrl held, WebKit's key is the character without the other
    // modifiers but Shift.
    assert_eq!(
        press(char_key(CharKey::Other, '_', '\x1f'), ctrl_shift),
        bytes("\x1f")
    );
    assert_eq!(
        press(char_key(CharKey::Digit(2), '@', '\0'), ctrl_shift),
        bytes("\0")
    );
}

#[test]
fn cmd_a_and_cmd_c_send_nothing() {
    assert_eq!(press(char_key(CharKey::Letter(b'A'), 'a', 'a'), META), None);
    assert_eq!(press(char_key(CharKey::Letter(b'C'), 'c', 'c'), META), None);
    let cmd_shift = Mods {
        shift: true,
        ..META
    };
    assert_eq!(
        press(char_key(CharKey::Letter(b'A'), 'A', 'A'), cmd_shift),
        None
    );
}

#[test]
fn shift_page_up_sends_nothing() {
    assert_eq!(press(Key::PageUp, SHIFT), None);
    assert_eq!(press(Key::PageDown, SHIFT), None);
    assert_eq!(press(Key::PageUp, NONE), bytes("\x1b[5~"));
    assert_eq!(press(Key::PageDown, CTRL), bytes("\x1b[6;5~"));
    assert_eq!(
        press(Key::PageUp, ALT),
        bytes("\x1b[5~"),
        "only Ctrl adds modifiers"
    );
}

#[test]
fn decckm_arrows_use_ss3() {
    let app = |key| encode_key(&KeyPress { key, mods: NONE }, true);
    assert_eq!(app(Key::Up), bytes("\x1bOA"));
    assert_eq!(app(Key::Left), bytes("\x1bOD"));
    assert_eq!(app(Key::Home), bytes("\x1bOH"));
    assert_eq!(app(Key::End), bytes("\x1bOF"));
    assert_eq!(press(Key::Up, NONE), bytes("\x1b[A"));
    assert_eq!(press(Key::End, NONE), bytes("\x1b[F"));
}

#[test]
fn modified_arrow_uses_csi_1_m() {
    assert_eq!(press(Key::Up, SHIFT), bytes("\x1b[1;2A"));
    assert_eq!(press(Key::Down, CTRL), bytes("\x1b[1;5B"));
    let all = Mods {
        meta: false,
        ..Mods {
            shift: true,
            alt: true,
            ctrl: true,
            meta: false,
        }
    };
    assert_eq!(press(Key::Right, all), bytes("\x1b[1;8C"));
    assert_eq!(press(Key::Left, META), None, "Cmd+arrow sends nothing");
    let app = encode_key(
        &KeyPress {
            key: Key::Home,
            mods: CTRL,
        },
        true,
    );
    assert_eq!(app, bytes("\x1b[1;5H"), "modifiers win over DECCKM");
}

#[test]
fn alt_f1_sends_nothing() {
    assert_eq!(press(Key::F(1), ALT), None);
    assert_eq!(press(Key::F(5), ALT), None);
    assert_eq!(press(Key::F(1), NONE), bytes("\x1bOP"));
    assert_eq!(press(Key::F(12), SHIFT), bytes("\x1b[24;2~"));
    let f: Vec<_> = (5..=12).map(|n| press(Key::F(n), NONE)).collect();
    let codes = ["15", "17", "18", "19", "20", "21", "23", "24"];
    assert_eq!(f, codes.map(|code| bytes(&format!("\x1b[{code}~"))));
    let ctrl_alt = Mods { alt: true, ..CTRL };
    assert_eq!(press(Key::F(1), ctrl_alt), bytes("\x1b[1;7P"));
}

#[test]
fn insert_and_delete() {
    assert_eq!(press(Key::Insert, NONE), bytes("\x1b[2~"));
    assert_eq!(press(Key::Insert, SHIFT), None);
    assert_eq!(press(Key::Delete, NONE), bytes("\x1b[3~"));
    assert_eq!(press(Key::Delete, META), bytes("\x1b[3;9~"));
}

#[test]
fn space_is_typed_by_the_keypress() {
    // Space's keyCode is below 48: the keydown leaves it to the keypress.
    let space = |text| Key::Char {
        code: CharKey::Space,
        key: Some(' '),
        text,
    };
    assert_eq!(press(space(Some(' ')), SHIFT), bytes(" "));
    assert_eq!(press(space(None), NONE), None);
}

#[test]
fn ctrl_alt_letter_sends_nothing() {
    let ctrl_alt = Mods { alt: true, ..CTRL };
    assert_eq!(
        press(char_key(CharKey::Letter(b'A'), 'a', '\x01'), ctrl_alt),
        None
    );
}

#[test]
fn a_one_unit_key_is_sent_on_the_keydown() {
    // `ev.key.length === 1` counts UTF-16 units: a Cyrillic letter is one,
    // and the keydown sends it whatever the keypress would type.
    let ef = Key::Char {
        code: CharKey::Letter(b'A'),
        key: Some('ф'),
        text: None,
    };
    assert_eq!(press(ef, NONE), bytes("ф"));
    // An astral character is two units: the keydown leaves it.
    let astral = Key::Char {
        code: CharKey::Other,
        key: Some('𝐀'),
        text: None,
    };
    assert_eq!(press(astral, NONE), None);
}

#[test]
fn a_keypress_without_a_character_types_nothing() {
    // `_keyPress` returns on a `charCode` of 0.
    let nul = Key::Char {
        code: CharKey::Space,
        key: Some(' '),
        text: Some('\0'),
    };
    assert_eq!(press(nul, NONE), None);
    assert_eq!(press(nul, ALT), None);
}
