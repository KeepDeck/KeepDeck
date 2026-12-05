//! Terminal colour types and the xterm standard's 256-colour table.

/// A terminal colour as carried in a `Cell`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TermColor {
    /// Use the renderer's default foreground / background. Lets the GPU
    /// side apply its theme without having to special-case this here.
    #[default]
    Default,
    /// 0-15 standard, 16-231 6x6x6 cube, 232-255 grayscale ramp.
    Indexed(u8),
    /// True colour (24-bit) from `SGR 38;2;r;g;b` / `SGR 48;2;r;g;b`.
    Rgb { r: u8, g: u8, b: u8 },
}

/// The xterm colour of a 256-colour index: the 6×6×6 cube (16–231) and the
/// grey ramp (232–255). `None` below 16: those sixteen are the theme's.
pub fn xterm_256(index: u8) -> Option<[u8; 3]> {
    match index {
        0..=15 => None,
        // 216-entry RGB cube. Standard ramp from xterm.
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            Some([level(i / 36 % 6), level(i / 6 % 6), level(i % 6)])
        }
        // 24-step grayscale ramp.
        232..=255 => {
            let v = 8 + 10 * (index - 232);
            Some([v, v, v])
        }
    }
}
