//! The colours a terminal is drawn in: data from the page, never literals in
//! Rust.

#[cfg(test)]
mod tests;

use keepdeck_vt::Palette;
use serde::Deserialize;
use ts_rs::TS;

/// A colour, straight alpha, 8 bits a channel — as the page's theme writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// The terminal's colours: one fact from the page (today `TERMINAL_THEME` in
/// packages/terminal-kit/src/theme.ts). Rust holds none of its values.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub struct TerminalTheme {
    pub foreground: Rgba,
    pub background: Rgba,
    pub cursor: Rgba,
    /// The text under a block cursor (the page's `cursorAccent`).
    pub cursor_text: Rgba,
    /// The page's `selectionBackground`.
    pub selection: Rgba,
    /// The tint over found text.
    pub found: Rgba,
    /// The tint over the found text the search stands on.
    pub found_current: Rgba,
    /// The scrollbar's thumb.
    pub scrollbar: Rgba,
    /// ANSI 0–15; 16–255 are the xterm standard (keepdeck-vt's `Colors`).
    pub ansi: [Rgba; 16],
}

impl TerminalTheme {
    /// The base colours the screen starts from: the theme's foreground,
    /// background, cursor and sixteen ANSI colours, their alpha dropped.
    pub fn palette(&self) -> Palette {
        let rgb = |color: Rgba| [color.r, color.g, color.b];
        Palette {
            foreground: rgb(self.foreground),
            background: rgb(self.background),
            cursor: rgb(self.cursor),
            ansi: self.ansi.map(rgb),
        }
    }
}
