//! The OSC sequences keepdeck-vt handles, each as xterm's handler for it
//! (`common/InputHandler.ts:2900-3140`) and the browser terminal's answer to
//! a colour query (`_handleColorEvent`, `browser/Terminal.ts:189-232`). The
//! title, the icon name, the working directory, the prompt marks and the
//! clipboard become facts.

use super::State;
use crate::color::{parse_color, rgb_string, Slot};
use crate::parser::Osc;
use crate::{Clipboard, Fact, LineNo, PromptMark};

const TITLE_AND_ICON_NAME: u32 = 0;
const ICON_NAME: u32 = 1;
const TITLE: u32 = 2;
const CWD: u32 = 7;
const HYPERLINK: u32 = 8;
const CLIPBOARD: u32 = 52;
const PROMPT: u32 = 133;
const INDEXED_COLOR: u32 = 4;
const FOREGROUND: u32 = 10;
const BACKGROUND: u32 = 11;
const CURSOR: u32 = 12;
const RESTORE_INDEXED: u32 = 104;
const RESTORE_FOREGROUND: u32 = 110;
const RESTORE_BACKGROUND: u32 = 111;
const RESTORE_CURSOR: u32 = 112;

/// OSC 10, 11 and 12 in order: a run of specs moves on to the next one.
const SPECIAL: [Slot; 3] = [Slot::Foreground, Slot::Background, Slot::Cursor];

impl State {
    pub(super) fn osc(&mut self, osc: Osc<'_>) {
        match osc.id {
            TITLE_AND_ICON_NAME => {
                self.facts.push(Fact::Title(osc.data.to_string()));
                self.facts.push(Fact::IconName(osc.data.to_string()));
            }
            ICON_NAME => self.facts.push(Fact::IconName(osc.data.to_string())),
            TITLE => self.facts.push(Fact::Title(osc.data.to_string())),
            CWD => self.facts.push(Fact::Cwd(osc.data.to_string())),
            CLIPBOARD => self
                .facts
                .extend(Clipboard::parse(osc.data).map(Fact::Clipboard)),
            PROMPT => {
                if let Some(mark) = PromptMark::parse(osc.data) {
                    let screen = self.buffers.active();
                    let line =
                        LineNo(self.buffers.first().0 + (screen.history() + screen.y) as u64);
                    let col = screen.x;
                    self.facts.push(Fact::Prompt { mark, line, col });
                }
            }
            HYPERLINK => self.pen.hyperlink(osc.data),
            INDEXED_COLOR => self.indexed_colors(osc.data),
            FOREGROUND => self.special_colors(osc.data, 0),
            BACKGROUND => self.special_colors(osc.data, 1),
            CURSOR => self.special_colors(osc.data, 2),
            RESTORE_INDEXED => self.restore_indexed(osc.data),
            RESTORE_FOREGROUND => self.restore(Slot::Foreground),
            RESTORE_BACKGROUND => self.restore(Slot::Background),
            RESTORE_CURSOR => self.restore(Slot::Cursor),
            _ => {}
        }
    }

    /// OSC 4 (`setOrReportIndexedColor`): `index;spec` pairs, each a set or,
    /// with the spec `?`, a report. A pair with a bad index or spec is
    /// skipped.
    fn indexed_colors(&mut self, data: &str) {
        let mut slots = data.split(';');
        while let (Some(index), Some(spec)) = (slots.next(), slots.next()) {
            let Some(index) = color_index(index) else {
                continue;
            };
            self.set_or_report(Slot::Indexed(index), spec);
        }
    }

    /// OSC 10/11/12 (`_setOrReportSpecialColor`): each spec goes to the next
    /// special colour from `first` on; extra specs are dropped.
    fn special_colors(&mut self, data: &str, first: usize) {
        for (slot, spec) in SPECIAL[first..].iter().zip(data.split(';')) {
            self.set_or_report(*slot, spec);
        }
    }

    fn set_or_report(&mut self, slot: Slot, spec: &str) {
        if spec == "?" {
            self.report_color(slot);
        } else if let Some(rgb) = parse_color(spec) {
            self.colors.set(slot, rgb);
            self.all_changed = true;
        }
    }

    /// The answer the browser terminal gives, ended by `ESC \` whatever ended
    /// the query.
    fn report_color(&mut self, slot: Slot) {
        let ident = match slot {
            Slot::Indexed(index) => format!("4;{index}"),
            Slot::Foreground => "10".to_string(),
            Slot::Background => "11".to_string(),
            Slot::Cursor => "12".to_string(),
        };
        let rgb = rgb_string(self.colors.get(slot));
        let reply = format!("\x1b]{ident};{rgb}\x1b\\");
        self.responses.extend_from_slice(reply.as_bytes());
    }

    /// OSC 104 (`restoreIndexedColor`): no data restores every indexed
    /// colour, otherwise the listed ones.
    fn restore_indexed(&mut self, data: &str) {
        if data.is_empty() {
            self.colors.restore_indexed(&self.palette);
            self.all_changed = true;
            return;
        }
        for index in data.split(';').filter_map(color_index) {
            self.restore(Slot::Indexed(index));
        }
    }

    fn restore(&mut self, slot: Slot) {
        self.colors.restore(slot, &self.palette);
        self.all_changed = true;
    }
}

/// A colour index as xterm reads one: decimal digits only, 0 to 255.
fn color_index(text: &str) -> Option<u8> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits = text.trim_start_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    if digits.len() > 3 {
        return None;
    }
    u8::try_from(digits.parse::<u16>().ok()?).ok()
}
