//! The G0–G3 character sets and which one GL shows, as xterm keeps them
//! (`common/data/Charsets.ts`, `common/services/CharsetService.ts`).

/// A character set a G set may hold: xterm's `CHARSETS`, by the final byte
/// that designates it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Charset {
    /// `B`: US ASCII, which maps nothing.
    #[default]
    Us,
    /// `0`: DEC Special Graphics, the line drawing set.
    DecSpecial,
    /// `A`: United Kingdom.
    Uk,
    /// `4`: Dutch.
    Dutch,
    /// `C` and `5`: Finnish.
    Finnish,
    /// `R`: French.
    French,
    /// `Q`: French Canadian.
    FrenchCanadian,
    /// `K`: German.
    German,
    /// `Y`: Italian.
    Italian,
    /// `E` and `6`: Norwegian/Danish.
    NorwegianDanish,
    /// `Z`: Spanish.
    Spanish,
    /// `H` and `7`: Swedish.
    Swedish,
    /// `=`: Swiss.
    Swiss,
}

impl Charset {
    /// The set an ESC designation's final selects; `None` for a final xterm
    /// registers no designation for.
    pub(crate) fn from_final(last: u8) -> Option<Self> {
        Some(match last {
            b'B' => Self::Us,
            b'0' => Self::DecSpecial,
            b'A' => Self::Uk,
            b'4' => Self::Dutch,
            b'C' | b'5' => Self::Finnish,
            b'R' => Self::French,
            b'Q' => Self::FrenchCanadian,
            b'K' => Self::German,
            b'Y' => Self::Italian,
            b'E' | b'6' => Self::NorwegianDanish,
            b'Z' => Self::Spanish,
            b'H' | b'7' => Self::Swedish,
            b'=' => Self::Swiss,
            _ => return None,
        })
    }

    /// What `c` prints as under this set. Only code points below 127 map;
    /// where xterm maps to two characters (Dutch `[` to "ij") the first is
    /// printed, as its `print` takes the first UTF-16 unit.
    pub(crate) fn map(self, c: char) -> char {
        if u32::from(c) >= 127 {
            return c;
        }
        let table: &[(char, char)] = match self {
            Self::Us => &[],
            Self::DecSpecial => &[
                ('`', '\u{25c6}'),
                ('a', '\u{2592}'),
                ('b', '\u{2409}'),
                ('c', '\u{240c}'),
                ('d', '\u{240d}'),
                ('e', '\u{240a}'),
                ('f', '\u{00b0}'),
                ('g', '\u{00b1}'),
                ('h', '\u{2424}'),
                ('i', '\u{240b}'),
                ('j', '\u{2518}'),
                ('k', '\u{2510}'),
                ('l', '\u{250c}'),
                ('m', '\u{2514}'),
                ('n', '\u{253c}'),
                ('o', '\u{23ba}'),
                ('p', '\u{23bb}'),
                ('q', '\u{2500}'),
                ('r', '\u{23bc}'),
                ('s', '\u{23bd}'),
                ('t', '\u{251c}'),
                ('u', '\u{2524}'),
                ('v', '\u{2534}'),
                ('w', '\u{252c}'),
                ('x', '\u{2502}'),
                ('y', '\u{2264}'),
                ('z', '\u{2265}'),
                ('{', '\u{03c0}'),
                ('|', '\u{2260}'),
                ('}', '\u{00a3}'),
                ('~', '\u{00b7}'),
            ],
            Self::Uk => &[('#', '£')],
            Self::Dutch => &[
                ('#', '£'),
                ('@', '¾'),
                ('[', 'i'),
                ('\\', '½'),
                (']', '|'),
                ('{', '¨'),
                ('|', 'f'),
                ('}', '¼'),
                ('~', '´'),
            ],
            Self::Finnish => &[
                ('[', 'Ä'),
                ('\\', 'Ö'),
                (']', 'Å'),
                ('^', 'Ü'),
                ('`', 'é'),
                ('{', 'ä'),
                ('|', 'ö'),
                ('}', 'å'),
                ('~', 'ü'),
            ],
            Self::French => &[
                ('#', '£'),
                ('@', 'à'),
                ('[', '°'),
                ('\\', 'ç'),
                (']', '§'),
                ('{', 'é'),
                ('|', 'ù'),
                ('}', 'è'),
                ('~', '¨'),
            ],
            Self::FrenchCanadian => &[
                ('@', 'à'),
                ('[', 'â'),
                ('\\', 'ç'),
                (']', 'ê'),
                ('^', 'î'),
                ('`', 'ô'),
                ('{', 'é'),
                ('|', 'ù'),
                ('}', 'è'),
                ('~', 'û'),
            ],
            Self::German => &[
                ('@', '§'),
                ('[', 'Ä'),
                ('\\', 'Ö'),
                (']', 'Ü'),
                ('{', 'ä'),
                ('|', 'ö'),
                ('}', 'ü'),
                ('~', 'ß'),
            ],
            Self::Italian => &[
                ('#', '£'),
                ('@', '§'),
                ('[', '°'),
                ('\\', 'ç'),
                (']', 'é'),
                ('`', 'ù'),
                ('{', 'à'),
                ('|', 'ò'),
                ('}', 'è'),
                ('~', 'ì'),
            ],
            Self::NorwegianDanish => &[
                ('@', 'Ä'),
                ('[', 'Æ'),
                ('\\', 'Ø'),
                (']', 'Å'),
                ('^', 'Ü'),
                ('`', 'ä'),
                ('{', 'æ'),
                ('|', 'ø'),
                ('}', 'å'),
                ('~', 'ü'),
            ],
            Self::Spanish => &[
                ('#', '£'),
                ('@', '§'),
                ('[', '¡'),
                ('\\', 'Ñ'),
                (']', '¿'),
                ('{', '°'),
                ('|', 'ñ'),
                ('}', 'ç'),
            ],
            Self::Swedish => &[
                ('@', 'É'),
                ('[', 'Ä'),
                ('\\', 'Ö'),
                (']', 'Å'),
                ('^', 'Ü'),
                ('`', 'é'),
                ('{', 'ä'),
                ('|', 'ö'),
                ('}', 'å'),
                ('~', 'ü'),
            ],
            Self::Swiss => &[
                ('#', 'ù'),
                ('@', 'à'),
                ('[', 'é'),
                ('\\', 'ç'),
                (']', 'ê'),
                ('^', 'î'),
                ('_', 'è'),
                ('`', 'ô'),
                ('{', 'ä'),
                ('|', 'ö'),
                ('}', 'ü'),
                ('~', 'û'),
            ],
        };
        table
            .iter()
            .find(|&&(from, _)| from == c)
            .map_or(c, |&(_, to)| to)
    }
}

/// The four G sets, which one GL shows (`glevel`), and the set GL maps
/// through (`charset`): DECRC restores the last alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Charsets {
    sets: [Charset; 4],
    level: usize,
    active: Charset,
}

impl Charsets {
    /// The set printed characters map through.
    pub(crate) fn active(&self) -> Charset {
        self.active
    }

    /// DECRC: GL maps through `charset`; the G sets and the level stay.
    pub(crate) fn restore(&mut self, charset: Charset) {
        self.active = charset;
    }

    /// LS0–LS3 and their right-hand forms (`setgLevel`).
    pub(crate) fn set_level(&mut self, level: usize) {
        self.level = level;
        self.active = self.sets[level];
    }

    /// A designation: G`g` holds `charset` (`setgCharset`).
    pub(crate) fn designate(&mut self, g: usize, charset: Charset) {
        self.sets[g] = charset;
        if self.level == g {
            self.active = charset;
        }
    }
}
