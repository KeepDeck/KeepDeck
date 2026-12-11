//! What input sends: the bytes keepdeck-vt encodes as xterm 5.5 does, but
//! for the one key KeepDeck encodes its own way; «paste and send» and «type
//! and send», each one command whose writes the terminal's ordered write
//! only carries out in order; dropped paths; and what a written input tells
//! of the person — whether a key only moved around.
//!
//! Terminals send a bare CR for both Enter and Shift+Enter, so a program
//! cannot tell a soft newline from submit; KeepDeck sends Shift+Enter as the
//! CSI-u `ESC [ 13 ; 2 u` (key 13, Enter; modifier 2, Shift), which agent
//! TUIs read as "insert a newline" without negotiating a keyboard protocol.

#[cfg(test)]
mod tests;

use keepdeck_vt::{encode_key, encode_paste, CharKey, Key, KeyPress, Modes, Mods};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::layout::ViewId;
use super::pointer::Pointer;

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

/// What goes around a dropped image's path: a bracketed paste, as a
/// terminal hands a pasted file over.
const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";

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

/// A key pressed, as the page reads it off the keyboard's events: the key,
/// for a character key the class of its `keyCode` (`value`: the letter or
/// the digit), its DOM `key` when that is one character and the character
/// its keypress types, and the modifiers held — Cmd is `meta`, Option
/// `alt`. Exactly the `press` column of keepdeck-vt's `keys.json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Press {
    pub key: PressKey,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub code: Option<CharCode>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub value: Option<u8>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub char: Option<char>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub text: Option<char>,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
}

/// The key pressed: a named key, or `Char`, a key that types a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub enum PressKey {
    Char,
    Backspace,
    Tab,
    Enter,
    Escape,
    Left,
    Up,
    Right,
    Down,
    Insert,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

/// The class of a character key's `keyCode`, as xterm's key rules tell
/// them apart: a letter (65–90) and a digit (48–57) name theirs in the
/// press's `value`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub enum CharCode {
    Letter,
    Digit,
    Space,
    BracketLeft,
    Backslash,
    BracketRight,
    Other,
}

impl From<&Press> for KeyPress {
    /// The press as keepdeck-vt encodes it. A character key that names no
    /// class, or a letter or a digit that names no value, is any other
    /// character key.
    fn from(press: &Press) -> KeyPress {
        let key = match press.key {
            PressKey::Char => Key::Char {
                code: char_key(press.code, press.value),
                key: press.char,
                text: press.text,
            },
            PressKey::Backspace => Key::Backspace,
            PressKey::Tab => Key::Tab,
            PressKey::Enter => Key::Enter,
            PressKey::Escape => Key::Escape,
            PressKey::Left => Key::Left,
            PressKey::Up => Key::Up,
            PressKey::Right => Key::Right,
            PressKey::Down => Key::Down,
            PressKey::Insert => Key::Insert,
            PressKey::Delete => Key::Delete,
            PressKey::Home => Key::Home,
            PressKey::End => Key::End,
            PressKey::PageUp => Key::PageUp,
            PressKey::PageDown => Key::PageDown,
            PressKey::F1 => Key::F(1),
            PressKey::F2 => Key::F(2),
            PressKey::F3 => Key::F(3),
            PressKey::F4 => Key::F(4),
            PressKey::F5 => Key::F(5),
            PressKey::F6 => Key::F(6),
            PressKey::F7 => Key::F(7),
            PressKey::F8 => Key::F(8),
            PressKey::F9 => Key::F(9),
            PressKey::F10 => Key::F(10),
            PressKey::F11 => Key::F(11),
            PressKey::F12 => Key::F(12),
        };
        KeyPress {
            key,
            mods: Mods {
                shift: press.shift,
                alt: press.alt,
                ctrl: press.ctrl,
                meta: press.meta,
            },
        }
    }
}

/// A character key's class as keepdeck-vt reads it.
fn char_key(code: Option<CharCode>, value: Option<u8>) -> CharKey {
    match (code, value) {
        (Some(CharCode::Letter), Some(letter)) => CharKey::Letter(letter),
        (Some(CharCode::Digit), Some(digit)) => CharKey::Digit(digit),
        (Some(CharCode::Space), _) => CharKey::Space,
        (Some(CharCode::BracketLeft), _) => CharKey::BracketLeft,
        (Some(CharCode::Backslash), _) => CharKey::Backslash,
        (Some(CharCode::BracketRight), _) => CharKey::BracketRight,
        (Some(CharCode::Letter | CharCode::Digit), None) | (Some(CharCode::Other) | None, _) => {
            CharKey::Other
        }
    }
}

/// A path dropped on a pane, and whether its file is an image.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Dropped {
    pub path: String,
    pub image: bool,
}

/// Input for a terminal, in the order the page sends it.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Input {
    /// A key the person pressed in `view`.
    Key { view: ViewId, press: Press },
    /// `text` typed — dictation, an input method's commit, the deck's
    /// typing — its line breaks as LF, then — when `submit` — Enter,
    /// written `by` the person or the deck, in `view` when the person typed
    /// it there.
    Text {
        text: String,
        submit: bool,
        #[serde(default)]
        by: Writer,
        #[serde(default)]
        #[ts(optional)]
        view: Option<ViewId>,
    },
    /// `text` pasted, then — when `submit` — Enter: «paste and send»,
    /// written `by` the person or the deck.
    Paste {
        text: String,
        submit: bool,
        #[serde(default)]
        by: Writer,
    },
    /// The text an input method composes in `view` and has not committed
    /// yet; empty: none.
    Compose { view: ViewId, text: String },
    /// `view` gained the focus, or lost it.
    Focus { view: ViewId, on: bool },
    /// Paths the person dropped on the pane.
    Drop { paths: Vec<Dropped> },
    /// The person pastes what the pasteboard holds — its text, or else the
    /// path of its image — in `view` when they paste there.
    Pasteboard {
        #[serde(default)]
        #[ts(optional)]
        view: Option<ViewId>,
    },
    /// The person's pointer over `view`.
    Pointer { view: ViewId, pointer: Pointer },
}

impl Input {
    /// Who wrote it: the deck only types and pastes.
    pub fn writer(&self) -> Writer {
        match self {
            Input::Text { by, .. } | Input::Paste { by, .. } => *by,
            Input::Key { .. }
            | Input::Compose { .. }
            | Input::Focus { .. }
            | Input::Drop { .. }
            | Input::Pasteboard { .. }
            | Input::Pointer { .. } => Writer::Person,
        }
    }

    /// The view it names, if it names one: every input the person gives
    /// through a hole — a key, a composition, the focus, the pointer, and
    /// typed text or a paste of the pasteboard when they name it — and none
    /// for the deck's text and paste, or a drop.
    pub fn named(&self) -> Option<ViewId> {
        match self {
            Input::Key { view, .. }
            | Input::Compose { view, .. }
            | Input::Focus { view, .. }
            | Input::Pointer { view, .. } => Some(*view),
            Input::Text { view, .. } | Input::Pasteboard { view } => *view,
            Input::Paste { .. } | Input::Drop { .. } => None,
        }
    }

    /// The view the person wrote it through: a key's, typed text's or a
    /// paste of the pasteboard's, when it names one; none for the rest,
    /// which writes through no view.
    pub fn view(&self) -> Option<ViewId> {
        match self {
            Input::Key { view, .. } => Some(*view),
            Input::Text { view, .. } | Input::Pasteboard { view } => *view,
            Input::Paste { .. }
            | Input::Compose { .. }
            | Input::Focus { .. }
            | Input::Drop { .. }
            | Input::Pointer { .. } => None,
        }
    }
}

/// What a written input tells: a person's key — and whether it only moved
/// around — or text, the person's or the deck's, which may have put words
/// in the program's composer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Entry {
    Key { navigation: bool },
    Text,
}

/// Which way a page key moves a view: toward older output, or newer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Up,
    Down,
}

/// The bytes a key press sends: xterm's, except KeepDeck's own Shift+Enter.
pub fn key_bytes(key: &KeyPress, modes: Modes) -> Option<Vec<u8>> {
    let mods = key.mods;
    if key.key == Key::Enter && mods.shift && !mods.alt && !mods.ctrl && !mods.meta {
        return Some(SHIFT_ENTER.to_vec());
    }
    encode_key(key, modes.cursor_keys_app)
}

/// Where an input goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    /// To the program: what bytes it writes is [`writes`]'s.
    Program(Input),
    /// A page key: the view it was pressed in pages, and nothing is sent.
    Page { view: ViewId, toward: Page },
    /// The text an input method composes in `view`.
    Compose { view: ViewId, text: String },
    /// `view` gained or lost the focus.
    Focus { view: ViewId, on: bool },
    /// The pasteboard is read for a paste the person made in `view`, if
    /// they made it in one.
    Pasteboard { view: Option<ViewId> },
    /// The pointer over `view`: what it does there is the view's.
    Pointer { view: ViewId, pointer: Pointer },
}

/// Where `input` goes. Shift+PageUp and Shift+PageDown page the view they
/// were pressed in, whatever else is held, as xterm does; every other key,
/// a text, a paste and dropped paths go to the program; the pointer goes
/// to the view it is over, which says what the program hears of it.
pub fn route(input: Input) -> Route {
    match input {
        Input::Key { view, press } => match (press.key, press.shift) {
            (PressKey::PageUp, true) => Route::Page {
                view,
                toward: Page::Up,
            },
            (PressKey::PageDown, true) => Route::Page {
                view,
                toward: Page::Down,
            },
            _ => Route::Program(Input::Key { view, press }),
        },
        Input::Compose { view, text } => Route::Compose { view, text },
        Input::Focus { view, on } => Route::Focus { view, on },
        Input::Pasteboard { view } => Route::Pasteboard { view },
        Input::Pointer { view, pointer } => Route::Pointer { view, pointer },
        input @ (Input::Text { .. } | Input::Paste { .. } | Input::Drop { .. }) => {
            Route::Program(input)
        }
    }
}

/// The writes `input` makes, in order, each to reach the program whole and
/// on its own, by the screen's `modes` when it is carried out.
///
/// - A key: its bytes, or nothing.
/// - Typed text: written as it is, each CR and CRLF made LF first — LF
///   inserts a soft newline in every agent, a CR would submit mid-text.
/// - A paste: one write — its line breaks as CR, inside `ESC [ 200 ~` …
///   `ESC [ 201 ~` only when the program asked for bracketed paste
///   (`?2004`), nothing else filtered.
/// - Submit, after either: Enter as a write of its own — inside the
///   brackets it would be pasted, not pressed.
/// - Dropped paths: one write, space-joined, an image's path bracketed
///   whatever the program asked — how a terminal hands a file over, so an
///   agent attaches it — every other path raw, since an agent may drop a
///   bracketed path that is no image; nothing quoted.
/// - What only a view or the pasteboard hears writes nothing.
///
/// An empty text writes nothing.
pub fn writes(input: &Input, modes: Modes) -> Vec<Vec<u8>> {
    let mut writes = Vec::new();
    match input {
        Input::Key { press, .. } => writes.extend(key_bytes(&press.into(), modes)),
        Input::Text { text, submit, .. } => {
            if !text.is_empty() {
                writes.push(text.replace("\r\n", "\n").replace('\r', "\n").into_bytes());
            }
            if *submit {
                writes.extend(key_bytes(&ENTER, modes));
            }
        }
        Input::Paste { text, submit, .. } => {
            if !text.is_empty() {
                writes.push(encode_paste(text, modes.bracketed_paste));
            }
            if *submit {
                writes.extend(key_bytes(&ENTER, modes));
            }
        }
        Input::Drop { paths } => {
            let dropped: Vec<String> = paths
                .iter()
                .map(|dropped| match dropped.image {
                    true => format!("{PASTE_START}{}{PASTE_END}", dropped.path),
                    false => dropped.path.clone(),
                })
                .collect();
            let dropped = dropped.join(" ");
            if !dropped.is_empty() {
                writes.push(dropped.into_bytes());
            }
        }
        Input::Compose { .. }
        | Input::Focus { .. }
        | Input::Pasteboard { .. }
        | Input::Pointer { .. } => {}
    }
    writes
}

/// What `input`, written as `written`, tells: a key — only a person
/// presses one — and whether it only moved around; or text, whoever wrote
/// it; nothing for one that wrote nothing.
pub fn entry(input: &Input, written: &[Vec<u8>]) -> Option<Entry> {
    if written.is_empty() {
        return None;
    }
    match input {
        Input::Key { .. } => Some(Entry::Key {
            navigation: navigation(&written.concat()),
        }),
        Input::Text { .. } | Input::Paste { .. } | Input::Drop { .. } => Some(Entry::Text),
        Input::Compose { .. }
        | Input::Focus { .. }
        | Input::Pasteboard { .. }
        | Input::Pointer { .. } => None,
    }
}

/// Whether `bytes` are one whole key that only moves — the cursor, or the
/// view — rather than commits anything: what tells a person reading a
/// waiting question back from one answering it. Read from the bytes a key
/// sends, one key at a time, so anything around such a key makes it none.
///
/// - `ESC [ … A-D`, `ESC O A-D`: the arrows, in normal and application
///   cursor mode, `…` the digits and `;` of their modified forms.
/// - `ESC [ … H`, `ESC [ … F`, `ESC O H`, `ESC O F`: Home and End.
/// - `ESC [ 5 ~`, `ESC [ 6 ~` and their `;` modified forms: PageUp and
///   PageDown — not Insert and Delete, which edit, nor a two-digit
///   function key.
/// - `ESC b`, `ESC f`: Option+Left and Option+Right, word-wise motion.
/// - `TAB`, `ESC [ Z`: Tab and Shift+Tab, which walk a prompt's options
///   without choosing one.
pub fn navigation(bytes: &[u8]) -> bool {
    match bytes {
        b"\t" => true,
        [0x1b, b'[', csi @ ..] => csi_navigation(csi),
        [0x1b, b'O', b'A' | b'B' | b'C' | b'D' | b'H' | b'F'] | [0x1b, b'b' | b'f'] => true,
        _ => false,
    }
}

/// Whether a CSI's parameters and final byte, after its `ESC [`, are a
/// key that only moves: an arrow, Home, End or Shift+Tab with any digits
/// and `;` before, or PageUp or PageDown with a modifier or none.
fn csi_navigation(csi: &[u8]) -> bool {
    let digits = |bytes: &[u8]| !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit);
    match csi {
        [params @ .., b'A' | b'B' | b'C' | b'D' | b'H' | b'F' | b'Z']
            if params.iter().all(|&b| b.is_ascii_digit() || b == b';') =>
        {
            true
        }
        [b'5' | b'6', b'~'] => true,
        [b'5' | b'6', b';', modifier @ .., b'~'] => digits(modifier),
        _ => false,
    }
}
