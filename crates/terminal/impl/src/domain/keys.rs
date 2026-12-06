//! What a key press sends: the bytes keepdeck-vt encodes as xterm 5.5 does,
//! but for the one key KeepDeck encodes its own way. Terminals send a bare CR
//! for both Enter and Shift+Enter, so a program cannot tell a soft newline
//! from submit; KeepDeck sends Shift+Enter as the CSI-u `ESC [ 13 ; 2 u`
//! (key 13, Enter; modifier 2, Shift), which agent TUIs read as "insert a
//! newline" without negotiating a keyboard protocol.

#[cfg(test)]
mod tests;

use keepdeck_vt::{encode_key, Key, KeyPress, Modes};

/// Shift+Enter, as KeepDeck sends it.
const SHIFT_ENTER: &[u8] = b"\x1b[13;2u";

/// The bytes a key press sends: xterm's, except KeepDeck's own Shift+Enter.
pub fn key_bytes(key: &KeyPress, modes: Modes) -> Option<Vec<u8>> {
    let mods = key.mods;
    if key.key == Key::Enter && mods.shift && !mods.alt && !mods.ctrl && !mods.meta {
        return Some(SHIFT_ENTER.to_vec());
    }
    encode_key(key, modes.cursor_keys_app)
}
