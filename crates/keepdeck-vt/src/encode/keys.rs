//! Key presses, as xterm 5.5 sends them in a macOS WebKit pane with
//! `macOptionIsMeta` off: `evaluateKeyboardEvent` on the keydown
//! (`common/input/Keyboard.ts:38-397`), then the browser terminal's
//! `_keyDown`, `_isThirdLevelShift` and `_keyPress`
//! (`browser/Terminal.ts:1001-1150`), which leave some keys to the keypress
//! that follows when the keydown was not cancelled.

#[cfg(test)]
mod tests;

use super::{cursor_keys, Arrow, CharKey, Key, KeyPress, Mods};

const ESC: u8 = 0x1B;
const DEL: u8 = 0x7F;

/// The bytes a key press sends, or `None` for none.
pub fn encode_key(press: &KeyPress, cursor_keys_app: bool) -> Option<Vec<u8>> {
    let mods = press.mods;
    let keydown = evaluate(press, cursor_keys_app);
    // Shift+PageUp/PageDown scroll the view and cancel the event.
    if keydown.scroll {
        return None;
    }
    // Option without Ctrl or Cmd is the third level: the keypress types it.
    if third_level_shift(mods) && keydown_code_above_47(press.key) {
        return key_press(press);
    }
    let Some(bytes) = keydown.key else {
        return deferred(press, keydown.cancel);
    };
    // The A–Z hack: a capital letter typed alone is left to the keypress.
    if let Key::Char { key: Some(key), .. } = press.key {
        if !mods.ctrl && !mods.alt && !mods.meta && key.is_ascii_uppercase() {
            return deferred(press, keydown.cancel);
        }
    }
    Some(bytes)
}

/// What `evaluateKeyboardEvent` makes of a keydown.
struct Keydown {
    key: Option<Vec<u8>>,
    /// The keydown cancels the event, so no keypress follows.
    cancel: bool,
    /// `PAGE_UP` or `PAGE_DOWN`: a scroll of the view.
    scroll: bool,
}

impl Keydown {
    fn send(bytes: &[u8]) -> Self {
        Self {
            key: Some(bytes.to_vec()),
            cancel: false,
            scroll: false,
        }
    }

    fn cancelling(bytes: &[u8]) -> Self {
        Self {
            cancel: true,
            ..Self::send(bytes)
        }
    }

    fn nothing() -> Self {
        Self {
            key: None,
            cancel: false,
            scroll: false,
        }
    }

    fn scroll() -> Self {
        Self {
            scroll: true,
            ..Self::nothing()
        }
    }
}

/// `evaluateKeyboardEvent` with `isMac` true and `macOptionIsMeta` false.
fn evaluate(press: &KeyPress, cursor_keys_app: bool) -> Keydown {
    let mods = press.mods;
    // Shift 1, Alt 2, Ctrl 4, Meta 8; a sequence carries modifiers + 1.
    let modifiers = u8::from(mods.shift)
        | u8::from(mods.alt) << 1
        | u8::from(mods.ctrl) << 2
        | u8::from(mods.meta) << 3;
    let modified = |prefix: &str, end: u8| {
        let sequence = format!("\x1b[{prefix};{}{}", modifiers + 1, char::from(end));
        Keydown::send(sequence.as_bytes())
    };
    // The arrows, Home and End: `CSI 1 ; m f` with modifiers, else as DECCKM
    // says.
    let cursor = |end: u8| {
        if modifiers != 0 {
            modified("1", end)
        } else {
            Keydown::send(&cursor_keys(end, 1, cursor_keys_app))
        }
    };
    let tilde = |code: &str| {
        if modifiers != 0 {
            modified(code, b'~')
        } else {
            Keydown::send(format!("\x1b[{code}~").as_bytes())
        }
    };
    match press.key {
        Key::Backspace => {
            let key = if mods.ctrl { 0x08 } else { DEL };
            if mods.alt {
                Keydown::send(&[ESC, key])
            } else {
                Keydown::send(&[key])
            }
        }
        Key::Tab if mods.shift => Keydown::send(b"\x1b[Z"),
        Key::Tab => Keydown::cancelling(b"\t"),
        Key::Enter if mods.alt => Keydown::cancelling(b"\x1b\r"),
        Key::Enter => Keydown::cancelling(b"\r"),
        Key::Escape if mods.alt => Keydown::cancelling(b"\x1b\x1b"),
        Key::Escape => Keydown::cancelling(b"\x1b"),
        Key::Left | Key::Right | Key::Up | Key::Down if mods.meta => Keydown::nothing(),
        // Option+Left and Option+Right move by word, as macOS does.
        Key::Left if modifiers == 2 => Keydown::send(b"\x1bb"),
        Key::Right if modifiers == 2 => Keydown::send(b"\x1bf"),
        Key::Left => cursor(Arrow::Left.final_byte()),
        Key::Right => cursor(Arrow::Right.final_byte()),
        Key::Up => cursor(Arrow::Up.final_byte()),
        Key::Down => cursor(Arrow::Down.final_byte()),
        Key::Insert if mods.shift || mods.ctrl => Keydown::nothing(),
        Key::Insert => Keydown::send(b"\x1b[2~"),
        Key::Delete => tilde("3"),
        Key::Home => cursor(b'H'),
        Key::End => cursor(b'F'),
        Key::PageUp | Key::PageDown if mods.shift => Keydown::scroll(),
        Key::PageUp if mods.ctrl => modified("5", b'~'),
        Key::PageDown if mods.ctrl => modified("6", b'~'),
        Key::PageUp => Keydown::send(b"\x1b[5~"),
        Key::PageDown => Keydown::send(b"\x1b[6~"),
        // F1–F4 are SS3 whatever DECCKM says.
        Key::F(n @ 1..=4) => {
            let end = b'P' + n - 1;
            if modifiers != 0 {
                modified("1", end)
            } else {
                Keydown::send(&[ESC, b'O', end])
            }
        }
        Key::F(n @ 5..=12) => {
            const CODES: [&str; 8] = ["15", "17", "18", "19", "20", "21", "23", "24"];
            tilde(CODES[usize::from(n - 5)])
        }
        Key::F(_) => Keydown::nothing(),
        Key::Char { code, key, .. } => character(code, key, mods),
    }
}

/// The default branch of `evaluateKeyboardEvent`: a character key.
fn character(code: CharKey, key: Option<char>, mods: Mods) -> Keydown {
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
            _ => return Keydown::nothing(),
        };
        return Keydown::send(&[control]);
    }
    // The Alt branch is not taken on macOS: Option is the third level.
    if meta && !alt && !ctrl && !shift {
        // Cmd+A selects all; nothing is sent.
        return Keydown::nothing();
    }
    let single = key.filter(|key| key.len_utf16() == 1);
    if let Some(key) = single {
        if !ctrl && !alt && !meta && code != CharKey::Space {
            return Keydown::send(key.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
    match key {
        Some('_') if ctrl => Keydown::send(&[0x1F]),
        Some('@') if ctrl => Keydown::send(&[0]),
        _ => Keydown::nothing(),
    }
}

/// `_isThirdLevelShift` on macOS with `macOptionIsMeta` off: Option without
/// Ctrl or Cmd.
fn third_level_shift(mods: Mods) -> bool {
    mods.alt && !mods.ctrl && !mods.meta
}

/// On the keydown, the third level is asked only of keys whose `keyCode` is
/// above 47: the character keys but Space, and F1–F12.
fn keydown_code_above_47(key: Key) -> bool {
    match key {
        Key::F(_) => true,
        Key::Char { code, .. } => code != CharKey::Space,
        _ => false,
    }
}

/// The keydown sent nothing and left the event to the keypress, unless it
/// cancelled it.
fn deferred(press: &KeyPress, cancelled: bool) -> Option<Vec<u8>> {
    if cancelled {
        None
    } else {
        key_press(press)
    }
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
