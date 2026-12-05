//! The colours a terminal is drawn in: data from the page, never literals in
//! Rust.

/// A colour, straight alpha, 8 bits a channel — as the page's theme writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// The terminal's colours: one fact from the page (today `TERMINAL_THEME` in
/// packages/terminal-kit/src/theme.ts). Rust holds none of its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalTheme {
    pub foreground: Rgba,
    pub background: Rgba,
    pub cursor: Rgba,
    /// The text under a block cursor (the page's `cursorAccent`).
    pub cursor_text: Rgba,
    /// The page's `selectionBackground`.
    pub selection: Rgba,
    /// ANSI 0–15; 16–255 are the xterm standard (`keepdeck_vt::xterm_256`).
    pub ansi: [Rgba; 16],
}
