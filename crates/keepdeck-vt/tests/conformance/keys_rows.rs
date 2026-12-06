//! The conformance tables as keepdeck-vt and the terminal both read them:
//! a table's rows, its fields and bytes, and the rows of `keys.json` as key
//! presses. The one copy of that reading: keepdeck-vt's test binary and the
//! terminal's key tests include this file with `#[path]`, each passing the
//! JSON through its own `include_str!`.

use keepdeck_vt::{CharKey, Key, KeyPress, Mods};
use serde_json::Value;

/// One row of `keys.json`, with what one of its columns sends.
pub struct KeyRow {
    /// Where the row stands, for a failure's message: the layout, the key
    /// and the modifiers.
    pub place: String,
    pub press: KeyPress,
    /// DECCKM.
    pub decckm: bool,
    /// What the column read sends.
    pub sends: Option<Vec<u8>>,
}

/// The rows of `keys.json`, each with what `column` sends: `xterm`, or
/// `today` (today's KeepDeck, the terminal's column).
pub fn rows(json: &str, column: &str) -> Vec<KeyRow> {
    fixture_rows(json)
        .iter()
        .map(|row| {
            let place = format!(
                "{} {} shift={} alt={} ctrl={} meta={} decckm={}",
                text(&row["layout"]),
                text(&row["code"]),
                row["shift"],
                row["alt"],
                row["ctrl"],
                row["meta"],
                row["decckm"],
            );
            KeyRow {
                place,
                press: press(&row["press"]),
                decckm: flag(&row["decckm"]),
                sends: bytes(&row[column]),
            }
        })
        .collect()
}

fn press(value: &Value) -> KeyPress {
    let mods = Mods {
        shift: flag(&value["shift"]),
        alt: flag(&value["alt"]),
        ctrl: flag(&value["ctrl"]),
        meta: flag(&value["meta"]),
    };
    let key = match text(&value["key"]) {
        "Backspace" => Key::Backspace,
        "Tab" => Key::Tab,
        "Enter" => Key::Enter,
        "Escape" => Key::Escape,
        "Left" => Key::Left,
        "Up" => Key::Up,
        "Right" => Key::Right,
        "Down" => Key::Down,
        "Insert" => Key::Insert,
        "Delete" => Key::Delete,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "Char" => Key::Char {
            code: char_key(value),
            key: one_char(&value["char"]),
            text: one_char(&value["text"]),
        },
        name => {
            let n = name.strip_prefix('F').and_then(|n| n.parse().ok());
            Key::F(n.unwrap_or_else(|| panic!("a key: {name}")))
        }
    };
    KeyPress { key, mods }
}

/// The class of the key's `keyCode`.
fn char_key(value: &Value) -> CharKey {
    let number = || {
        let n = value["value"].as_u64().expect("the class's value");
        u8::try_from(n).expect("fits")
    };
    match text(&value["code"]) {
        "Letter" => CharKey::Letter(number()),
        "Digit" => CharKey::Digit(number()),
        "Space" => CharKey::Space,
        "BracketLeft" => CharKey::BracketLeft,
        "Backslash" => CharKey::Backslash,
        "BracketRight" => CharKey::BracketRight,
        "Other" => CharKey::Other,
        code => panic!("a key class: {code}"),
    }
}

fn one_char(value: &Value) -> Option<char> {
    if value.is_null() {
        return None;
    }
    let mut chars = text(value).chars();
    let char = chars.next().expect("one character");
    assert!(chars.next().is_none(), "one character: {value}");
    Some(char)
}

/// The rows of a conformance table, `tests/conformance/*.json`.
pub fn fixture_rows(json: &str) -> Vec<Value> {
    fixture_part(json, "rows")
        .as_array()
        .expect("a table has rows")
        .clone()
}

/// A part of a conformance table: its `header` or its `rows`.
pub fn fixture_part(json: &str, part: &str) -> Value {
    let mut fixture: Value = serde_json::from_str(json).expect("the fixture is JSON");
    fixture[part].take()
}

/// A fixture's bytes, written as lowercase hex.
pub fn unhex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2), "whole bytes: {text}");
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
        .collect()
}

/// A fixture field read as text.
pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_else(|| panic!("text: {value}"))
}

/// A fixture field read as a flag.
pub fn flag(value: &Value) -> bool {
    value.as_bool().unwrap_or_else(|| panic!("a flag: {value}"))
}

/// A fixture's bytes: hex, or `null` for none.
pub fn bytes(value: &Value) -> Option<Vec<u8>> {
    (!value.is_null()).then(|| unhex(text(value)))
}
