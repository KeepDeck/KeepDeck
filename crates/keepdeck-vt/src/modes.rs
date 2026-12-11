//! The modes a program sets that the caller acts on: how keys, pastes, focus
//! and the mouse are reported, and which screen is shown.

/// The modes the caller reads to encode input and to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modes {
    /// DECCKM (`?1`): cursor keys send application sequences.
    pub cursor_keys_app: bool,
    /// `?2004`: pastes are bracketed.
    pub bracketed_paste: bool,
    /// `?1004`: focus changes are reported.
    pub focus_reporting: bool,
    /// `?47`, `?1047` or `?1049`: the alternate screen is shown.
    pub alt_screen: bool,
    /// `?2026`: a synchronized update is open.
    pub synchronized_output: bool,
    pub mouse: MouseProtocol,
}

/// Which mouse events are reported and how they are encoded; the two are set
/// apart (`?9`/`?1000`/`?1002`/`?1003` and `?1006`/`?1016`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MouseProtocol {
    pub tracking: MouseTracking,
    pub encoding: MouseEncoding,
}

impl MouseProtocol {
    /// Which mouse events the program hears: those its tracking asks for,
    /// in SGR (`?1006`, or `?1016` in pixels). Without SGR it hears none,
    /// as a program that tracks nothing: its clicks and its wheel stay the
    /// terminal's.
    pub fn reported(self) -> MouseTracking {
        match self.encoding {
            MouseEncoding::Default => MouseTracking::Off,
            MouseEncoding::Sgr | MouseEncoding::SgrPixels => self.tracking,
        }
    }
}

/// Which mouse events are reported (xterm's NONE, X10, VT200, DRAG, ANY).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseTracking {
    #[default]
    Off,
    /// `?9`: presses only.
    X10,
    /// `?1000`: presses and releases.
    Normal,
    /// `?1002`: and motion while a button is held.
    ButtonEvent,
    /// `?1003`: and all motion.
    AnyEvent,
}

/// How a mouse report is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseEncoding {
    /// xterm's DEFAULT, `CSI M` and three bytes: never sent, the program
    /// hears no mouse ([`MouseProtocol::reported`]).
    #[default]
    Default,
    /// `?1006`: `CSI < … M/m`.
    Sgr,
    /// `?1016`: SGR with pixel coordinates.
    SgrPixels,
}

/// The modes only the screen reads: xterm's DEC private modes and ANSI modes
/// that `CoreService.reset` resets (RIS and DECSTR).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScreenModes {
    /// DECOM (`?6`).
    pub(crate) origin: bool,
    /// DECAWM (`?7`).
    pub(crate) wraparound: bool,
    /// `?45`.
    pub(crate) reverse_wraparound: bool,
    /// DECNKM (`?66`, `ESC =`, `ESC >`).
    pub(crate) application_keypad: bool,
    /// IRM (`CSI 4 h`).
    pub(crate) insert: bool,
}

impl Default for ScreenModes {
    fn default() -> Self {
        Self {
            origin: false,
            wraparound: true,
            reverse_wraparound: false,
            application_keypad: false,
            insert: false,
        }
    }
}
