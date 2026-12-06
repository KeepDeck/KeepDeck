//! Colours: what a cell carries, the base colours the caller gives, the
//! colours the screen shows, and the colour specs a program sets them with
//! (OSC 4/10/11/12, xterm's `parseColor`, `common/input/XParseColor.ts`).

#[cfg(test)]
mod tests;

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
/// 256-colour table above the sixteen ANSI colours, as a program last set
/// them.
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

    pub(crate) fn get(&self, slot: Slot) -> [u8; 3] {
        match slot {
            Slot::Indexed(index) => self.indexed(index),
            Slot::Foreground => self.foreground,
            Slot::Background => self.background,
            Slot::Cursor => self.cursor,
        }
    }

    pub(crate) fn set(&mut self, slot: Slot, rgb: [u8; 3]) {
        match slot {
            Slot::Indexed(index) => self.indexed[usize::from(index)] = rgb,
            Slot::Foreground => self.foreground = rgb,
            Slot::Background => self.background = rgb,
            Slot::Cursor => self.cursor = rgb,
        }
    }

    /// The slot back to its colour in `palette` (`ThemeService.restoreColor`).
    pub(crate) fn restore(&mut self, slot: Slot, palette: &Palette) {
        let base = Self::new(palette);
        self.set(slot, base.get(slot));
    }

    /// Every indexed colour back to its colour in `palette` (OSC 104 with no
    /// index); the special colours stay.
    pub(crate) fn restore_indexed(&mut self, palette: &Palette) {
        self.indexed = Self::new(palette).indexed;
    }
}

/// A colour a program sets, reports or restores: an indexed one (OSC 4,
/// 104) or a special one (OSC 10/11/12, 110/111/112).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slot {
    Indexed(u8),
    Foreground,
    Background,
    Cursor,
}

/// xterm's `parseColor`: `rgb:h/h/h` with 1 to 4 hex digits, as many in each
/// channel, scaled to 8 bits; or `#` with 3, 6, 9 or 12 hex digits, each
/// channel shifted to 8 bits. Case does not matter; anything else is no
/// colour.
pub(crate) fn parse_color(spec: &str) -> Option<[u8; 3]> {
    if let Some(rgb) = strip_prefix_ignore_case(spec, "rgb:") {
        let mut channels = rgb.split('/');
        let (r, g, b) = (channels.next()?, channels.next()?, channels.next()?);
        let digits = r.len();
        if channels.next().is_some()
            || !(1..=4).contains(&digits)
            || [r, g, b].iter().any(|c| c.len() != digits || !is_hex(c))
        {
            return None;
        }
        let base = f64::from((1u32 << (4 * digits)) - 1);
        let scale = |c: &str| {
            let value = u32::from_str_radix(c, 16).unwrap_or(0);
            // JS `Math.round` of a non-negative number.
            (f64::from(value) / base * 255.0).round() as u8
        };
        return Some([scale(r), scale(g), scale(b)]);
    }
    let hex = spec.strip_prefix('#')?;
    if !is_hex(hex) || ![3, 6, 9, 12].contains(&hex.len()) {
        return None;
    }
    let digits = hex.len() / 3;
    let channel = |i: usize| {
        let value = u32::from_str_radix(&hex[digits * i..digits * (i + 1)], 16).unwrap_or(0);
        let byte = match digits {
            1 => value << 4,
            2 => value,
            3 => value >> 4,
            _ => value >> 8,
        };
        byte as u8
    };
    Some([channel(0), channel(1), channel(2)])
}

/// xterm's `toRgbString` at 16 bits: each channel's byte twice.
pub(crate) fn rgb_string(rgb: [u8; 3]) -> String {
    let [r, g, b] = rgb;
    format!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}")
}

fn is_hex(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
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
