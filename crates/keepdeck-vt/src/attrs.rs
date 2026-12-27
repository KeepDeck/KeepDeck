//! What a cell shows besides its text and colours: its flags and its
//! underline style.

/// A cell's flags, bit-packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellFlags(u16);

/// How a cell is underlined (xterm's `UnderlineStyle`, SGR 4 and its
/// sub-parameters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UnderlineStyle {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

impl UnderlineStyle {
    /// The style of SGR `4:n`, for `n` from 0 to 5.
    pub(crate) fn from_code(code: u16) -> Self {
        match code {
            1 => Self::Single,
            2 => Self::Double,
            3 => Self::Curly,
            4 => Self::Dotted,
            5 => Self::Dashed,
            _ => Self::None,
        }
    }

    fn code(self) -> u16 {
        match self {
            Self::None => 0,
            Self::Single => 1,
            Self::Double => 2,
            Self::Curly => 3,
            Self::Dotted => 4,
            Self::Dashed => 5,
        }
    }
}

impl CellFlags {
    pub(crate) const BOLD: u16 = 1 << 0;
    pub(crate) const FAINT: u16 = 1 << 1;
    pub(crate) const ITALIC: u16 = 1 << 2;
    const UNDERLINE_SHIFT: u16 = 3;
    const UNDERLINE_MASK: u16 = 0b111 << Self::UNDERLINE_SHIFT;
    pub(crate) const INVERSE: u16 = 1 << 6;
    pub(crate) const STRIKE: u16 = 1 << 7;
    pub(crate) const BLINK: u16 = 1 << 8;
    pub(crate) const HIDDEN: u16 = 1 << 9;
    /// The head of a cluster more than one column wide; its spacer follows.
    pub(crate) const WIDE: u16 = 1 << 10;
    /// The second column of a wide cluster: it has no text of its own.
    pub(crate) const SPACER: u16 = 1 << 11;
    pub(crate) const OVERLINE: u16 = 1 << 12;
    /// Written under DECSCA: DECSED and DECSEL leave it.
    pub(crate) const PROTECTED: u16 = 1 << 13;
    /// OSC 8 presence on a display-only cell. Never a stored style bit.
    pub(crate) const LINK_MARKER: u16 = 1 << 14;

    /// The flags as one word, as a stored line keeps them.
    pub(crate) fn bits(self) -> u16 {
        self.0
    }

    pub(crate) fn from_bits(bits: u16) -> Self {
        Self(bits)
    }

    pub(crate) fn contains(self, flag: u16) -> bool {
        self.0 & flag != 0
    }

    pub(crate) fn set(&mut self, flag: u16, on: bool) {
        if on {
            self.0 |= flag;
        } else {
            self.0 &= !flag;
        }
    }

    const KNOWN: u16 = Self::BOLD
        | Self::FAINT
        | Self::ITALIC
        | Self::UNDERLINE_MASK
        | Self::INVERSE
        | Self::STRIKE
        | Self::BLINK
        | Self::HIDDEN
        | Self::OVERLINE
        | Self::PROTECTED;

    pub(crate) fn with_underline_style(self, style: UnderlineStyle) -> Self {
        Self(self.0 & !Self::UNDERLINE_MASK | style.code() << Self::UNDERLINE_SHIFT)
    }

    pub(crate) fn style_bits(self) -> u16 {
        self.bits() & !(Self::WIDE | Self::SPACER | Self::LINK_MARKER)
    }

    pub(crate) fn from_style_bits(bits: u16) -> Option<Self> {
        if bits & !Self::KNOWN != 0 {
            return None;
        }
        let underline = (bits & Self::UNDERLINE_MASK) >> Self::UNDERLINE_SHIFT;
        if underline > UnderlineStyle::Dashed.code() {
            return None;
        }
        Some(Self::from_bits(bits))
    }

    pub fn bold(self) -> bool {
        self.contains(Self::BOLD)
    }
    pub fn faint(self) -> bool {
        self.contains(Self::FAINT)
    }
    pub fn italic(self) -> bool {
        self.contains(Self::ITALIC)
    }
    pub fn inverse(self) -> bool {
        self.contains(Self::INVERSE)
    }
    pub fn strike(self) -> bool {
        self.contains(Self::STRIKE)
    }
    pub fn hidden(self) -> bool {
        self.contains(Self::HIDDEN)
    }
    pub fn wide_char(self) -> bool {
        self.contains(Self::WIDE)
    }
    pub fn wide_char_spacer(self) -> bool {
        self.contains(Self::SPACER)
    }
    pub(crate) fn protected(self) -> bool {
        self.contains(Self::PROTECTED)
    }
    pub fn underline_style(self) -> UnderlineStyle {
        UnderlineStyle::from_code((self.0 & Self::UNDERLINE_MASK) >> Self::UNDERLINE_SHIFT)
    }
    /// SGR 53, cleared by 55.
    pub fn overline(self) -> bool {
        self.contains(Self::OVERLINE)
    }
}

#[cfg(test)]
mod tests {
    use super::{CellFlags, UnderlineStyle};

    #[test]
    fn flags_round_trip_underline_style() {
        let styles = [
            UnderlineStyle::None,
            UnderlineStyle::Single,
            UnderlineStyle::Double,
            UnderlineStyle::Curly,
            UnderlineStyle::Dotted,
            UnderlineStyle::Dashed,
        ];
        let mut neighbours = CellFlags::default();
        neighbours.set(CellFlags::ITALIC, true);
        neighbours.set(CellFlags::INVERSE, true);
        for style in styles {
            let flags = neighbours.with_underline_style(style);
            assert_eq!(flags.underline_style(), style);
            assert!(
                flags.italic() && flags.inverse(),
                "{style:?} keeps the flags beside it"
            );
            assert_eq!(flags.with_underline_style(UnderlineStyle::None), neighbours);
        }
    }
}
