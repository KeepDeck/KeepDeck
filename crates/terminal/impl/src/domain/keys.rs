//! What input sends: the bytes keepdeck-vt encodes as xterm 5.5 does, but
//! for the one key KeepDeck encodes its own way, and «paste and send», one
//! command whose writes the terminal's ordered write only carries out in
//! order.
//!
//! Terminals send a bare CR for both Enter and Shift+Enter, so a program
//! cannot tell a soft newline from submit; KeepDeck sends Shift+Enter as the
//! CSI-u `ESC [ 13 ; 2 u` (key 13, Enter; modifier 2, Shift), which agent
//! TUIs read as "insert a newline" without negotiating a keyboard protocol.

#[cfg(test)]
mod tests;

use keepdeck_vt::{encode_key, encode_paste, Key, KeyPress, Modes, Mods};
use serde::Deserialize;
use ts_rs::TS;

/// Shift+Enter, as KeepDeck sends it.
const SHIFT_ENTER: &[u8] = b"\x1b[13;2u";

/// Enter, with nothing held: what submits a line.
const ENTER: KeyPress = KeyPress {
    key: Key::Enter,
    mods: Mods {
        shift: false,
        alt: false,
        ctrl: false,
        meta: false,
    },
};

/// Who input comes from: the person at the keyboard, or the deck writing
/// for them (a task's delivery, mail, an agent's `pane_write`). The
/// person's input brings the terminal's views back to the newest output;
/// the deck's moves none of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Writer {
    /// Input written before anyone said who wrote it was the person's.
    #[default]
    Person,
    Deck,
}

/// Input for a terminal's program that is more than one key press.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Input {
    /// `text` pasted, then — when `submit` — Enter: «paste and send»,
    /// written `by` the person or the deck.
    Paste {
        text: String,
        submit: bool,
        #[serde(default)]
        by: Writer,
    },
}

impl Input {
    /// Who wrote it.
    pub fn writer(&self) -> Writer {
        match self {
            Input::Paste { by, .. } => *by,
        }
    }
}

/// The bytes a key press sends: xterm's, except KeepDeck's own Shift+Enter.
pub fn key_bytes(key: &KeyPress, modes: Modes) -> Option<Vec<u8>> {
    let mods = key.mods;
    if key.key == Key::Enter && mods.shift && !mods.alt && !mods.ctrl && !mods.meta {
        return Some(SHIFT_ENTER.to_vec());
    }
    encode_key(key, modes.cursor_keys_app)
}

/// The writes `input` makes, in order, each to reach the program whole and
/// on its own, by the screen's `modes` when it is carried out. A paste is
/// one write — its line breaks as CR, inside `ESC [ 200 ~` … `ESC [ 201 ~`
/// only when the program asked for bracketed paste (`?2004`), nothing else
/// filtered — and an empty text writes nothing. Submit is Enter as a write
/// of its own after it: inside the brackets it would be pasted, not
/// pressed.
pub fn writes(input: &Input, modes: Modes) -> Vec<Vec<u8>> {
    match input {
        Input::Paste { text, submit, .. } => {
            let mut writes = Vec::new();
            if !text.is_empty() {
                writes.push(encode_paste(text, modes.bracketed_paste));
            }
            if *submit {
                writes.extend(key_bytes(&ENTER, modes));
            }
            writes
        }
    }
}
