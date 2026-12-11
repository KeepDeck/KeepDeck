//! What the user does, as the bytes a program reads: key presses, pastes,
//! mouse reports, wheel turns and Option+click, each encoded as xterm 5.5
//! encodes it in a macOS WebKit pane (`macOptionIsMeta` off).

mod keys;
mod mouse;
mod move_to_cell;
mod paste;

pub use keys::encode_key;
pub(crate) use mouse::MouseReports;
pub(crate) use move_to_cell::move_to_cell;
pub use paste::encode_paste;

/// The modifiers held. Cmd is `meta`, Option is `alt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
}

impl Mods {
    /// Whether a wheel turn with these held is read at all: not with Shift,
    /// as xterm reads no vertical scroll then (`Viewport.getLinesScrolled`
    /// and `_getPixelsScrolled`, `browser/Viewport.ts:301-304, 349-352`) —
    /// it neither reports, nor sends arrows, nor scrolls, nor carries a part
    /// of a line to the next turn.
    pub fn reads_wheel(self) -> bool {
        !self.shift
    }
}

/// One key pressed, with the modifiers held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    pub key: Key,
    pub mods: Mods,
}

/// The key pressed: a named key, or a character key as WebKit on macOS
/// reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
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
    /// F1 to F12.
    F(u8),
    /// A key that types a character: the class of its `keyCode`, its DOM
    /// `key` when that is one character (with Ctrl held, the character
    /// without modifiers but Shift), and the character its keypress types
    /// (`charCode`; with Option, the Option-level character).
    Char {
        code: CharKey,
        key: Option<char>,
        text: Option<char>,
    },
}

/// The classes of `keyCode` xterm's key rules tell apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharKey {
    /// `keyCode` 65–90: the letter, `b'A'..=b'Z'`.
    Letter(u8),
    /// `keyCode` 48–57: the digit, `0..=9`.
    Digit(u8),
    /// `keyCode` 32.
    Space,
    /// `keyCode` 219.
    BracketLeft,
    /// `keyCode` 220.
    Backslash,
    /// `keyCode` 221.
    BracketRight,
    /// Any other character key (its `keyCode` is 48 or above).
    Other,
}

/// A mouse event over the screen: its cell (0-based, row 0 the top screen
/// row), its position in pixels (for `?1016`), the button, what it did and
/// the modifiers (Cmd is not reported).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseEvent {
    pub col: usize,
    pub row: usize,
    pub x: u32,
    pub y: u32,
    pub button: MouseButton,
    pub action: MouseAction,
    pub mods: Mods,
}

/// The buttons xterm's browser path reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    /// A move with no button held.
    None,
    Wheel,
}

/// What the button did. For the wheel, `Up` turns toward older output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseAction {
    Up,
    Down,
    Move,
}

/// What a wheel turn does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wheel {
    /// These bytes go to the program: a mouse report, or arrow keys on a
    /// screen with no scrollback.
    Send(Vec<u8>),
    /// The caller scrolls its view of the scrollback.
    ScrollView,
    /// Nothing happens.
    Nothing,
}

/// The cursor keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arrow {
    Up,
    Down,
    Right,
    Left,
}

impl Arrow {
    /// The final byte of its sequences.
    fn final_byte(self) -> u8 {
        match self {
            Self::Up => b'A',
            Self::Down => b'B',
            Self::Right => b'C',
            Self::Left => b'D',
        }
    }
}

/// `count` presses of a cursor key with no modifier, by its final byte:
/// `ESC [ f`, or `ESC O f` under DECCKM. No count, no bytes.
fn cursor_keys(final_byte: u8, count: usize, cursor_keys_app: bool) -> Vec<u8> {
    let intro = if cursor_keys_app { b'O' } else { b'[' };
    [0x1B, intro, final_byte].repeat(count)
}

/// `count` presses of an arrow key with no modifier.
fn arrows(arrow: Arrow, count: usize, cursor_keys_app: bool) -> Vec<u8> {
    cursor_keys(arrow.final_byte(), count, cursor_keys_app)
}
