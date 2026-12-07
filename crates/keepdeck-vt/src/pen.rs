//! The pen: the attributes the next printed cell takes, modelled as xterm's
//! `AttributeData` splits them, so saving, restoring and erasing behave as
//! xterm's do (`common/buffer/AttributeData.ts`, and SGR in
//! `common/InputHandler.ts`).

use std::sync::Arc;

use crate::charset::Charset;
use crate::parser::Params;
use crate::{Cell, CellFlags, TermColor, UnderlineStyle};

/// xterm's attribute words, which DECSC saves and DECRC restores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Words {
    pub(crate) fg: TermColor,
    pub(crate) bg: TermColor,
    /// Bold, faint, italic, inverse, strike, blink, hidden, overline,
    /// protected.
    pub(crate) flags: CellFlags,
    /// Underlined (xterm's `FgFlags.UNDERLINE`); the style is in `Extended`.
    pub(crate) underline: bool,
    /// The extended attributes apply (xterm's `BgFlags.HAS_EXTENDED`).
    pub(crate) extended: bool,
}

/// xterm's extended attributes: what the words only point at.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Extended {
    pub(crate) style: UnderlineStyle,
    pub(crate) color: Option<TermColor>,
    pub(crate) link: Option<Arc<str>>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Pen {
    pub(crate) words: Words,
    pub(crate) ext: Extended,
}

/// The cursor DECSC saves: the column, the screen row, the pen's words and
/// the active GL table. The row is a place on the screen, as DEC defines
/// it: scrolling does not move it; a resize moves it with its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SavedCursor {
    pub(crate) x: usize,
    pub(crate) row: usize,
    pub(crate) words: Words,
    pub(crate) charset: Charset,
}

impl Pen {
    /// A cell holding `ch`, written with the pen.
    pub(crate) fn cell(&self, ch: char) -> Cell {
        let words = self.words;
        // A cell's underline: the style when the extended attributes apply,
        // single when only the underline bit is set (`getUnderlineStyle`).
        let style = match (words.underline, words.extended) {
            (false, _) => UnderlineStyle::None,
            (true, true) => self.ext.style,
            (true, false) => UnderlineStyle::Single,
        };
        let (color, link) = if words.extended {
            (self.ext.color, self.ext.link.clone())
        } else {
            (None, None)
        };
        Cell::new(
            ch,
            words.fg,
            words.bg,
            words.flags.with_underline_style(style),
            color,
            link,
        )
    }

    /// An empty cell in the pen's attributes: what a wide pair's broken half
    /// and a wide cluster's padding become.
    pub(crate) fn blank(&self) -> Cell {
        self.cell(Cell::EMPTY)
    }

    /// An erased cell: empty, in the pen's background colour and nothing else
    /// (`_eraseAttrData`).
    pub(crate) fn erased(&self) -> Cell {
        Cell::new(
            Cell::EMPTY,
            TermColor::Default,
            self.words.bg,
            CellFlags::default(),
            None,
            None,
        )
    }

    /// DECSCA (`CSI Ps " q`).
    pub(crate) fn select_protected(&mut self, param: i32) {
        match param {
            1 => self.words.flags.set(CellFlags::PROTECTED, true),
            0 | 2 => self.words.flags.set(CellFlags::PROTECTED, false),
            _ => {}
        }
    }

    /// `updateExtended`: the extended attributes apply while they hold an
    /// underline style or a link.
    fn update_extended(&mut self) {
        self.words.extended = self.ext.style != UnderlineStyle::None || self.ext.link.is_some();
    }

    /// SGR (`charAttributes`).
    pub(crate) fn sgr(&mut self, params: &Params) {
        let mut i = 0;
        while i < params.len() {
            let p = params.get(i);
            let flags = &mut self.words.flags;
            match p {
                30..=37 => self.words.fg = TermColor::Indexed((p - 30) as u8),
                40..=47 => self.words.bg = TermColor::Indexed((p - 40) as u8),
                90..=97 => self.words.fg = TermColor::Indexed((p - 90) as u8 | 8),
                100..=107 => self.words.bg = TermColor::Indexed((p - 100) as u8 | 8),
                0 => self.reset_sgr(),
                1 => flags.set(CellFlags::BOLD, true),
                3 => flags.set(CellFlags::ITALIC, true),
                4 => {
                    let style = params.sub(i).first().copied().unwrap_or(1);
                    self.underline(style);
                }
                5 => flags.set(CellFlags::BLINK, true),
                7 => flags.set(CellFlags::INVERSE, true),
                8 => flags.set(CellFlags::HIDDEN, true),
                9 => flags.set(CellFlags::STRIKE, true),
                2 => flags.set(CellFlags::FAINT, true),
                21 => self.underline(2),
                22 => {
                    flags.set(CellFlags::BOLD, false);
                    flags.set(CellFlags::FAINT, false);
                }
                23 => flags.set(CellFlags::ITALIC, false),
                24 => self.underline(0),
                25 => flags.set(CellFlags::BLINK, false),
                27 => flags.set(CellFlags::INVERSE, false),
                28 => flags.set(CellFlags::HIDDEN, false),
                29 => flags.set(CellFlags::STRIKE, false),
                39 => self.words.fg = TermColor::Default,
                49 => self.words.bg = TermColor::Default,
                38 | 48 | 58 => i += self.extended_colour(params, i),
                53 => flags.set(CellFlags::OVERLINE, true),
                55 => flags.set(CellFlags::OVERLINE, false),
                59 => {
                    self.ext.color = None;
                    self.update_extended();
                }
                _ => {}
            }
            i += 1;
        }
    }

    /// SGR 0 (`_processSGR0`): the words go back to the defaults; the link
    /// stays.
    fn reset_sgr(&mut self) {
        self.words = Words::default();
        self.ext.style = UnderlineStyle::None;
        self.ext.color = None;
        self.update_extended();
    }

    /// `_processUnderline`: style 0 removes the underline; an empty style or
    /// one above 5 is single.
    fn underline(&mut self, style: i32) {
        let style = if style == -1 || style > 5 { 1 } else { style };
        self.ext.style = UnderlineStyle::from_code(style as u16);
        self.words.underline = style != 0;
        self.update_extended();
    }

    /// SGR 38, 48 and 58 (`_extractColor`): the colour's parameters, in
    /// semicolon or colon form. Returns how many parameters it took beyond
    /// the first.
    fn extended_colour(&mut self, params: &Params, at: usize) -> usize {
        // [target, mode, colour space, v1, v2, v3]
        let mut accu = [0, 0, -1, 0, 0, 0];
        let mut space = 0;
        let mut advance = 0;
        loop {
            set(&mut accu, advance + space, params.get(at + advance));
            let sub = params.sub(at + advance);
            if !sub.is_empty() {
                let mut i = 0;
                loop {
                    if accu[1] == 5 {
                        space = 1;
                    }
                    set(&mut accu, advance + i + 1 + space, sub[i]);
                    i += 1;
                    if i >= sub.len() || i + advance + 1 + space >= accu.len() {
                        break;
                    }
                }
                break;
            }
            if (accu[1] == 5 && advance + space >= 2) || (accu[1] == 2 && advance + space >= 5) {
                break;
            }
            if accu[1] != 0 {
                space = 1;
            }
            advance += 1;
            if advance + at >= params.len() || advance + space >= accu.len() {
                break;
            }
        }
        for value in &mut accu[2..] {
            if *value == -1 {
                *value = 0;
            }
        }
        let colour = match accu[1] {
            2 => Some(TermColor::Rgb {
                r: (accu[3] & 0xFF) as u8,
                g: (accu[4] & 0xFF) as u8,
                b: (accu[5] & 0xFF) as u8,
            }),
            5 => Some(TermColor::Indexed((accu[3] & 0xFF) as u8)),
            _ => None,
        };
        if let Some(colour) = colour {
            match accu[0] {
                38 => self.words.fg = colour,
                48 => self.words.bg = colour,
                _ => self.ext.color = Some(colour),
            }
        }
        advance
    }

    /// OSC 8 (`setHyperlink`): `params;uri` opens a link, `;` closes it.
    pub(crate) fn hyperlink(&mut self, data: &str) {
        let mut args = data.split(';');
        let (Some(params), Some(uri)) = (args.next(), args.next()) else {
            return;
        };
        if !uri.is_empty() {
            self.ext.link = Some(Arc::from(uri));
        } else if params.is_empty() {
            self.ext.link = None;
        } else {
            return;
        }
        self.update_extended();
    }
}

/// `accu[at] = value` where xterm's array would grow: past the six slots the
/// value is never read.
fn set(accu: &mut [i32; 6], at: usize, value: i32) {
    if let Some(slot) = accu.get_mut(at) {
        *slot = value;
    }
}
