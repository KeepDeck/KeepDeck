//! Key presses, as xterm 5.5 sends them in a macOS WebKit pane with
//! `macOptionIsMeta` off: `evaluateKeyboardEvent` on the keydown
//! (`common/input/Keyboard.ts:38-397`), then the browser terminal's
//! `_keyDown`, `_isThirdLevelShift` and `_keyPress`
//! (`browser/Terminal.ts:1001-1150`), which leave some keys to the keypress
//! that follows.

#[cfg(test)]
mod tests;

use super::{cursor_keys, Arrow, CharKey, Key, KeyPress, Mods};

const ESC: u8 = 0x1B;
const DEL: u8 = 0x7F;

/// The bytes a key press sends, or `None` for none.
///
/// Where `_keyDown` cancels the event or leaves it to the keypress changes
/// no byte, so it is not modelled: Tab, Enter and Escape, which cancel,
/// always send on the keydown; Shift+PageUp/PageDown (a view scroll) and
/// Cmd+A (select all) send nothing, and no named key has a keypress; and the
/// A–Z hack leaves a capital letter typed alone to the keypress, which types
/// the same letter.
pub fn encode_key(press: &KeyPress, cursor_keys_app: bool) -> Option<Vec<u8>> {
    // Option without Ctrl or Cmd is the third level: on a character key or
    // an F-key the keypress types it. (`_isThirdLevelShift` asks the keydown
    // only of a `keyCode` above 47, which Space's is not, but Option+Space
    // sends nothing on the keydown and reaches the keypress all the same.)
    if third_level_shift(press.mods) && matches!(press.key, Key::F(_) | Key::Char { .. }) {
        return key_press(press);
    }
    // A keydown that sends nothing leaves the event to the keypress.
    evaluate(press, cursor_keys_app).or_else(|| key_press(press))
}

fn send(bytes: &[u8]) -> Option<Vec<u8>> {
    Some(bytes.to_vec())
}

/// `evaluateKeyboardEvent` with `isMac` true and `macOptionIsMeta` false.
fn evaluate(press: &KeyPress, cursor_keys_app: bool) -> Option<Vec<u8>> {
    let mods = press.mods;
    // Shift 1, Alt 2, Ctrl 4, Meta 8; a sequence carries modifiers + 1.
    let modifiers = u8::from(mods.shift)
        | u8::from(mods.alt) << 1
        | u8::from(mods.ctrl) << 2
        | u8::from(mods.meta) << 3;
    let modified = |prefix: &str, end: u8| {
        let sequence = format!("\x1b[{prefix};{}{}", modifiers + 1, char::from(end));
        Some(sequence.into_bytes())
    };
    // The arrows, Home and End: `CSI 1 ; m f` with modifiers, else as DECCKM
    // says.
    let cursor = |end: u8| {
        if modifiers != 0 {
            modified("1", end)
        } else {
            send(&cursor_keys(end, 1, cursor_keys_app))
        }
    };
    let tilde = |code: &str| {
        if modifiers != 0 {
            modified(code, b'~')
        } else {
            send(format!("\x1b[{code}~").as_bytes())
        }
    };
    match press.key {
        Key::Backspace => {
            let key = if mods.ctrl { 0x08 } else { DEL };
            if mods.alt {
                send(&[ESC, key])
            } else {
                send(&[key])
            }
        }
        Key::Tab if mods.shift => send(b"\x1b[Z"),
        Key::Tab => send(b"\t"),
        Key::Enter if mods.alt => send(b"\x1b\r"),
        Key::Enter => send(b"\r"),
        Key::Escape if mods.alt => send(b"\x1b\x1b"),
        Key::Escape => send(b"\x1b"),
        Key::Left | Key::Right | Key::Up | Key::Down if mods.meta => None,
        // Option+Left and Option+Right move by word, as macOS does.
        Key::Left if modifiers == 2 => send(b"\x1bb"),
        Key::Right if modifiers == 2 => send(b"\x1bf"),
        Key::Left => cursor(Arrow::Left.final_byte()),
        Key::Right => cursor(Arrow::Right.final_byte()),
        Key::Up => cursor(Arrow::Up.final_byte()),
        Key::Down => cursor(Arrow::Down.final_byte()),
        Key::Insert if mods.shift || mods.ctrl => None,
        Key::Insert => send(b"\x1b[2~"),
        Key::Delete => tilde("3"),
        Key::Home => cursor(b'H'),
        Key::End => cursor(b'F'),
        // Shift+PageUp/PageDown scroll the view.
        Key::PageUp | Key::PageDown if mods.shift => None,
        Key::PageUp if mods.ctrl => modified("5", b'~'),
        Key::PageDown if mods.ctrl => modified("6", b'~'),
        Key::PageUp => send(b"\x1b[5~"),
        Key::PageDown => send(b"\x1b[6~"),
        // F1–F4 are SS3 whatever DECCKM says.
        Key::F(n @ 1..=4) => {
            let end = b'P' + n - 1;
            if modifiers != 0 {
                modified("1", end)
            } else {
                send(&[ESC, b'O', end])
            }
        }
        Key::F(n @ 5..=12) => {
            const CODES: [&str; 8] = ["15", "17", "18", "19", "20", "21", "23", "24"];
            tilde(CODES[usize::from(n - 5)])
        }
        Key::F(_) => None,
        Key::Char { code, key, .. } => character(code, key, mods),
    }
}

/// The default branch of `evaluateKeyboardEvent`: a character key.
fn character(code: CharKey, key: Option<char>, mods: Mods) -> Option<Vec<u8>> {
    let Mods {
        shift,
        alt,
        ctrl,
        meta,
    } = mods;
    if ctrl && !shift && !alt && !meta {
        let control = match code {
            CharKey::Letter(letter @ b'A'..=b'Z') => letter - 64,
            CharKey::Space => 0,
            // Ctrl+3 to Ctrl+7: ESC, FS, GS, RS and US.
            CharKey::Digit(digit @ 3..=7) => digit - 3 + 27,
            CharKey::Digit(8) => DEL,
            CharKey::BracketLeft => ESC,
            CharKey::Backslash => 0x1C,
            CharKey::BracketRight => 0x1D,
            _ => return None,
        };
        return send(&[control]);
    }
    // The Alt branch is not taken on macOS (Option is the third level), and
    // the Cmd branch only selects all: neither sends.
    let single = key.filter(|key| key.len_utf16() == 1);
    if let Some(key) = single {
        if !ctrl && !alt && !meta && code != CharKey::Space {
            return send(key.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
    match key {
        Some('_') if ctrl => send(&[0x1F]),
        Some('@') if ctrl => send(&[0]),
        _ => None,
    }
}

/// `_isThirdLevelShift` on macOS with `macOptionIsMeta` off: Option without
/// Ctrl or Cmd.
fn third_level_shift(mods: Mods) -> bool {
    mods.alt && !mods.ctrl && !mods.meta
}

/// `_keyPress`: the character the key types, unless Ctrl or Cmd is held.
/// Only a character key has a keypress.
fn key_press(press: &KeyPress) -> Option<Vec<u8>> {
    let Key::Char {
        text: Some(text), ..
    } = press.key
    else {
        return None;
    };
    let mods = press.mods;
    if text == '\0' || ((mods.alt || mods.ctrl || mods.meta) && !third_level_shift(mods)) {
        return None;
    }
    Some(text.encode_utf8(&mut [0; 4]).as_bytes().to_vec())
}
