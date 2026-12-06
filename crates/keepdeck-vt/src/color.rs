//! Colours: what a cell carries, the base colours the caller gives, and the
//! colours the screen shows.

/// A terminal colour as carried in a `Cell`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TermColor {
    /// The default foreground or background.
    #[default]
    Default,
    /// 0-15 standard, 16-231 6x6x6 cube, 232-255 grayscale ramp.
    Indexed(u8),
    /// True colour (24-bit) from `SGR 38;2;r;g;b` / `SGR 48;2;r;g;b`.
    Rgb { r: u8, g: u8, b: u8 },
}

/// The base colours, as the caller's theme gives them: the default
/// foreground and background, the cursor, and the sixteen ANSI colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub cursor: [u8; 3],
    pub ansi: [[u8; 3]; 16],
}

/// The colours the screen shows: the palette's, with the xterm standard's
/// 256-colour table above the sixteen ANSI colours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colors {
    foreground: [u8; 3],
    background: [u8; 3],
    cursor: [u8; 3],
    indexed: [[u8; 3]; 256],
}

impl Colors {
    pub(crate) fn new(palette: &Palette) -> Self {
        let mut indexed = [[0; 3]; 256];
        for (index, colour) in indexed.iter_mut().enumerate() {
            *colour = palette
                .ansi
                .get(index)
                .copied()
                .unwrap_or_else(|| xterm_256(index as u8));
        }
        Self {
            foreground: palette.foreground,
            background: palette.background,
            cursor: palette.cursor,
            indexed,
        }
    }

    pub fn foreground(&self) -> [u8; 3] {
        self.foreground
    }

    pub fn background(&self) -> [u8; 3] {
        self.background
    }

    pub fn cursor(&self) -> [u8; 3] {
        self.cursor
    }

    pub fn indexed(&self, index: u8) -> [u8; 3] {
        self.indexed[usize::from(index)]
    }
}

/// The xterm colour of a 256-colour index from 16 up: the 6×6×6 cube
/// (16–231) and the grey ramp (232–255).
fn xterm_256(index: u8) -> [u8; 3] {
    if index >= 232 {
        let v = 8 + 10 * (index - 232);
        return [v, v, v];
    }
    let i = index - 16;
    let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
    [level(i / 36 % 6), level(i / 6 % 6), level(i % 6)]
}
