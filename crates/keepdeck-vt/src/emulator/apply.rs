//! Each parser action applied as xterm's `InputHandler` applies it
//! (`common/InputHandler.ts`). A sequence is matched by its prefix, its
//! intermediates and its final together, and only the ones xterm registers
//! do anything: any other changes nothing.

use std::mem;

use super::State;
use crate::charset::Charset;
use crate::encode::MouseReports;
use crate::modes::ScreenModes;
use crate::parser::{ident, Action, Dcs, DcsId, Flow, Params};
use crate::pen::{Pen, SavedCursor};
use crate::screen::{Print, Screen};
use crate::{CursorShape, MouseEncoding, MouseTracking};

// The controls xterm executes (`InputHandler.ts:274-288`).
const BEL: char = '\x07';
const BS: char = '\x08';
const HT: char = '\x09';
const LF: char = '\x0A';
const VT: char = '\x0B';
const FF: char = '\x0C';
const CR: char = '\x0D';
const SO: char = '\x0E';
const SI: char = '\x0F';
const IND: char = '\u{84}';
const NEL: char = '\u{85}';
const HTS: char = '\u{88}';

// The CSI sequences xterm registers (`InputHandler.ts:220-272`).
const ICH: u32 = ident(b"", b'@');
pub(crate) const SL: u32 = ident(b" ", b'@');
const CUU: u32 = ident(b"", b'A');
const SR: u32 = ident(b" ", b'A');
const CUD: u32 = ident(b"", b'B');
const CUF: u32 = ident(b"", b'C');
const CUB: u32 = ident(b"", b'D');
const CNL: u32 = ident(b"", b'E');
const CPL: u32 = ident(b"", b'F');
const CHA: u32 = ident(b"", b'G');
const CUP: u32 = ident(b"", b'H');
const CHT: u32 = ident(b"", b'I');
pub(crate) const ED: u32 = ident(b"", b'J');
pub(crate) const DECSED: u32 = ident(b"?", b'J');
const EL: u32 = ident(b"", b'K');
const DECSEL: u32 = ident(b"?", b'K');
pub(crate) const IL: u32 = ident(b"", b'L');
pub(crate) const DL: u32 = ident(b"", b'M');
pub(crate) const DCH: u32 = ident(b"", b'P');
pub(crate) const SU: u32 = ident(b"", b'S');
pub(crate) const SD: u32 = ident(b"", b'T');
const ECH: u32 = ident(b"", b'X');
const CBT: u32 = ident(b"", b'Z');
const HPA: u32 = ident(b"", b'`');
const HPR: u32 = ident(b"", b'a');
pub(crate) const REP: u32 = ident(b"", b'b');
const DA1: u32 = ident(b"", b'c');
const DA2: u32 = ident(b">", b'c');
const VPA: u32 = ident(b"", b'd');
const VPR: u32 = ident(b"", b'e');
const HVP: u32 = ident(b"", b'f');
const TBC: u32 = ident(b"", b'g');
const SM: u32 = ident(b"", b'h');
const DECSET: u32 = ident(b"?", b'h');
const RM: u32 = ident(b"", b'l');
const DECRST: u32 = ident(b"?", b'l');
pub(crate) const SGR: u32 = ident(b"", b'm');
const DSR: u32 = ident(b"", b'n');
const DECDSR: u32 = ident(b"?", b'n');
pub(crate) const DECSTR: u32 = ident(b"!", b'p');
const DECSCUSR: u32 = ident(b" ", b'q');
pub(crate) const DECSTBM: u32 = ident(b"", b'r');
const SCOSC: u32 = ident(b"", b's');
const XTWINOPS: u32 = ident(b"", b't');
const SCORC: u32 = ident(b"", b'u');
const DECIC: u32 = ident(b"'", b'}');
pub(crate) const DECDC: u32 = ident(b"'", b'~');
const DECSCA: u32 = ident(b"\"", b'q');
const DECRQM_ANSI: u32 = ident(b"$", b'p');
const DECRQM: u32 = ident(b"?$", b'p');

// The ESC sequences xterm registers (`InputHandler.ts:337-367`).
const DECSC: u32 = ident(b"", b'7');
const DECRC: u32 = ident(b"", b'8');
const ESC_IND: u32 = ident(b"", b'D');
const ESC_NEL: u32 = ident(b"", b'E');
const ESC_HTS: u32 = ident(b"", b'H');
pub(crate) const RI: u32 = ident(b"", b'M');
const DECKPAM: u32 = ident(b"", b'=');
const DECKPNM: u32 = ident(b"", b'>');
pub(crate) const RIS: u32 = ident(b"", b'c');
const LS2: u32 = ident(b"", b'n');
const LS3: u32 = ident(b"", b'o');
const LS3R: u32 = ident(b"", b'|');
const LS2R: u32 = ident(b"", b'}');
const LS1R: u32 = ident(b"", b'~');
const DEFAULT_CHARSET_AT: u32 = ident(b"%", b'@');
const DEFAULT_CHARSET_G: u32 = ident(b"%", b'G');
const DECALN: u32 = ident(b"#", b'8');

/// The G set each designating intermediate selects (xterm's `GLEVEL`); `/`
/// designates nothing.
const DESIGNATORS: &[(u8, Option<usize>)] = &[
    (b'(', Some(0)),
    (b')', Some(1)),
    (b'*', Some(2)),
    (b'+', Some(3)),
    (b'-', Some(1)),
    (b'.', Some(2)),
    (b'/', None),
];

/// A count parameter: 0 or missing is 1 (`params[0] || 1`).
pub(crate) fn count(param: i32) -> i64 {
    i64::from(param.max(1))
}

/// A DECRQM answer (DECRPM): 1 set, 2 reset.
fn set_or_reset(on: bool) -> u8 {
    if on {
        1
    } else {
        2
    }
}

/// DECRPM's "permanently set" and "permanently reset".
const PERMANENTLY_SET: u8 = 3;
const PERMANENTLY_RESET: u8 = 4;

impl State {
    /// Applies one parser action. Stops the read right after an action that
    /// opens a synchronized update (`?2026h`, also while one is open) or
    /// closes an open one (`?2026l`, DECSTR or RIS), so the caller sees what
    /// stands before an update, and the update whole, before the bytes
    /// after it.
    pub(super) fn apply(&mut self, action: Action<'_>) -> Flow {
        let open = self.modes.synchronized_output;
        let prints = matches!(action, Action::Print(_) | Action::PrintAscii(_));
        // A sequence that dispatches nothing (an ignored CSI, one a CAN or
        // SUB aborts, SOS/PM/APC ended by 0x9C) leaves the run going, where
        // xterm's next print is a call of its own. That call only blanks the
        // wide pair the cursor stands in; a print here overwrites no half of
        // a pair without blanking the other (wide-pair hygiene), with the
        // same pen, so the cells come out the same.
        let continues = mem::replace(&mut self.printing, prints);
        match action {
            Action::Print(chars) => self.print(chars, continues),
            Action::PrintAscii(run) => self.print_ascii(run, continues),
            Action::Execute(c) => {
                self.execute(c);
                self.join = 0;
            }
            Action::Csi { ident, params } => {
                self.csi(ident, params);
                self.join = 0;
            }
            Action::Esc { ident } => {
                self.join = 0;
                self.esc(ident);
            }
            Action::DcsUnhook(dcs) => {
                if let Some(dcs) = dcs {
                    self.dcs(dcs);
                }
                self.join = 0;
            }
            Action::OscEnd(osc) => {
                if let Some(osc) = osc {
                    self.osc(osc);
                }
                self.join = 0;
            }
        }
        let opened = mem::take(&mut self.opened);
        if opened || (open && !self.modes.synchronized_output) {
            Flow::Stop
        } else {
            Flow::Continue
        }
    }

    fn screen(&mut self) -> &mut Screen {
        self.buffers.active_mut()
    }

    fn origin(&self) -> bool {
        self.screen_modes.origin
    }

    /// A run of printed code points, each mapped through the GL set;
    /// `continues` the run the last action printed.
    fn print(&mut self, chars: &[char], continues: bool) {
        let charset = self.charsets.active();
        let print = Print {
            pen: &self.pen,
            wraparound: self.screen_modes.wraparound,
            insert: self.screen_modes.insert,
        };
        let screen = self.buffers.active_mut();
        if !continues {
            screen.begin_print(&self.pen);
        }
        for &c in chars {
            screen.print(charset.map(c), &print, &mut self.join);
        }
    }

    fn print_ascii(&mut self, run: &[u8], continues: bool) {
        let charset = self.charsets.active();
        let print = Print {
            pen: &self.pen,
            wraparound: self.screen_modes.wraparound,
            insert: self.screen_modes.insert,
        };
        let screen = self.buffers.active_mut();
        if !continues {
            screen.begin_print(&self.pen);
        }
        screen.print_ascii(run, charset, &print, &mut self.join);
    }

    fn execute(&mut self, c: char) {
        let origin = self.origin();
        let fill = self.pen.erased();
        match c {
            LF | VT | FF => {
                let new_line_mode = self.new_line_mode;
                self.screen().line_feed(&fill, new_line_mode);
            }
            CR => self.screen().x = 0,
            BS => {
                let reverse = self.screen_modes.reverse_wraparound;
                self.screen().backspace(reverse, origin);
            }
            HT => self.screen().tab(1),
            SO => self.charsets.set_level(1),
            SI => self.charsets.set_level(0),
            IND => self.screen().index(&fill, origin),
            NEL => {
                let screen = self.screen();
                screen.x = 0;
                screen.index(&fill, origin);
            }
            HTS => self.screen().set_tab(),
            // The bell is not reported yet.
            BEL => {}
            _ => {}
        }
    }

    fn csi(&mut self, ident: u32, params: &Params) {
        let origin = self.origin();
        let fill = self.pen.erased();
        let p0 = params.get(0);
        let n = count(p0);
        let times = n as usize;
        let screen = self.buffers.active_mut();
        match ident {
            ICH => screen.insert_chars(times, &fill, origin),
            SL => screen.shift_columns(0, times, false, &fill),
            SR => screen.shift_columns(0, times, true, &fill),
            CUU => screen.cursor_up(n, origin),
            CUD => screen.cursor_down(n, origin),
            CUF | HPR => screen.move_cursor(n, 0, origin),
            CUB => screen.move_cursor(-n, 0, origin),
            CNL => {
                screen.cursor_down(n, origin);
                screen.x = 0;
            }
            CPL => {
                screen.cursor_up(n, origin);
                screen.x = 0;
            }
            CHA | HPA => {
                let y = screen.y as i64;
                screen.set_cursor(n - 1, y, origin);
            }
            CUP | HVP => {
                let col = if params.len() >= 2 {
                    count(params.get(1)) - 1
                } else {
                    0
                };
                screen.set_cursor(col, n - 1, origin);
            }
            VPA => {
                let x = screen.x as i64;
                screen.set_cursor(x, n - 1, origin);
            }
            VPR => screen.move_cursor(0, n, origin),
            CHT => screen.tab(times),
            CBT => screen.back_tab(times),
            ED => screen.erase_in_display(p0, &fill, false, origin),
            DECSED => screen.erase_in_display(p0, &fill, true, origin),
            EL => screen.erase_in_line(p0, &fill, false, origin),
            DECSEL => screen.erase_in_line(p0, &fill, true, origin),
            IL => screen.insert_lines(times, &fill, origin),
            DL => screen.delete_lines(times, &fill, origin),
            DCH => screen.delete_chars(times, &fill, origin),
            ECH => screen.erase_chars(times, &fill, origin),
            SU => screen.scroll_up(times, &fill),
            SD => screen.scroll_down(times),
            DECIC => {
                let x = screen.x;
                screen.shift_columns(x, times, true, &fill);
            }
            DECDC => {
                let x = screen.x;
                screen.shift_columns(x, times, false, &fill);
            }
            TBC => screen.clear_tabs(p0),
            DECSTBM => {
                let bottom = (params.len() >= 2).then(|| params.get(1));
                screen.set_region(p0, bottom, origin);
            }
            REP => self.repeat(times),
            SM | RM => {
                let on = ident == SM;
                for mode in params.iter() {
                    match mode {
                        4 => self.screen_modes.insert = on,
                        20 => self.new_line_mode = on,
                        _ => {}
                    }
                }
            }
            DECSET | DECRST => {
                for mode in params.iter() {
                    self.set_private_mode(mode, ident == DECSET);
                }
            }
            SGR => self.pen.sgr(params),
            DSR => self.device_status(p0, ""),
            DECDSR if p0 == 6 => self.device_status(p0, "?"),
            // xterm's `termName` is "xterm": DA1 and DA2 answer as xterm.
            DA1 if p0 == 0 => self.responses.extend_from_slice(b"\x1b[?1;2c"),
            DA2 if p0 == 0 => self.responses.extend_from_slice(b"\x1b[>0;276;0c"),
            // Every window operation is off (xterm's `windowOptions` is
            // empty): consumed, with no answer.
            XTWINOPS => {}
            DECRQM_ANSI => {
                let state = match p0 {
                    2 => PERMANENTLY_RESET,
                    4 => set_or_reset(self.screen_modes.insert),
                    12 => PERMANENTLY_SET,
                    20 => set_or_reset(self.new_line_mode),
                    _ => 0,
                };
                let reply = format!("\x1b[{p0};{state}$y");
                self.responses.extend_from_slice(reply.as_bytes());
            }
            DECRQM => {
                let state = self.private_mode_state(p0);
                let reply = format!("\x1b[?{p0};{state}$y");
                self.responses.extend_from_slice(reply.as_bytes());
            }
            DECSTR => self.soft_reset(),
            DECSCUSR => {
                let style = p0.max(1);
                match style {
                    1 | 2 => self.cursor.shape = CursorShape::Block,
                    3 | 4 => self.cursor.shape = CursorShape::Underline,
                    5 | 6 => self.cursor.shape = CursorShape::Bar,
                    _ => {}
                }
                self.cursor.blink = style % 2 == 1;
            }
            SCOSC => self.save_cursor(),
            SCORC => self.restore_cursor(),
            DECSCA => self.pen.select_protected(p0),
            _ => {}
        }
    }

    fn esc(&mut self, ident: u32) {
        let origin = self.origin();
        let fill = self.pen.erased();
        match ident {
            DECSC => self.save_cursor(),
            DECRC => self.restore_cursor(),
            ESC_IND => self.screen().index(&fill, origin),
            ESC_NEL => {
                let screen = self.screen();
                screen.x = 0;
                screen.index(&fill, origin);
            }
            ESC_HTS => self.screen().set_tab(),
            RI => self.screen().reverse_index(&fill, origin),
            DECKPAM => self.screen_modes.application_keypad = true,
            DECKPNM => self.screen_modes.application_keypad = false,
            RIS => self.full_reset(),
            LS2 | LS2R => self.charsets.set_level(2),
            LS3 | LS3R => self.charsets.set_level(3),
            LS1R => self.charsets.set_level(1),
            DEFAULT_CHARSET_AT | DEFAULT_CHARSET_G => {
                self.charsets.set_level(0);
                self.charsets.designate(0, Charset::Us);
            }
            DECALN => {
                let pen = Pen {
                    words: self.pen.words,
                    ..Pen::default()
                };
                self.screen().align(&pen.cell('E'), origin);
            }
            _ => self.designate(ident),
        }
    }

    /// `ESC I F`: G`n` holds the set `F` names, for the intermediates xterm
    /// registers and the finals it knows.
    fn designate(&mut self, ident: u32) {
        let (intermediate, last) = ((ident >> 8) as u8, ident as u8);
        if ident >> 16 != 0 {
            return;
        }
        let Some(&(_, level)) = DESIGNATORS.iter().find(|(i, _)| *i == intermediate) else {
            return;
        };
        if let (Some(level), Some(charset)) = (level, Charset::from_final(last)) {
            self.charsets.designate(level, charset);
        }
    }

    /// DECSET and DECRST (`setModePrivate`, `resetModePrivate`).
    fn set_private_mode(&mut self, mode: i32, on: bool) {
        let mouse = &mut self.modes.mouse;
        match mode {
            1 => self.modes.cursor_keys_app = on,
            2 if on => {
                for level in 0..4 {
                    self.charsets.designate(level, Charset::Us);
                }
            }
            6 => {
                self.screen_modes.origin = on;
                self.buffers.active_mut().set_cursor(0, 0, on);
            }
            7 => self.screen_modes.wraparound = on,
            12 => self.cursor.blink = on,
            25 => self.cursor.hidden = !on,
            45 => self.screen_modes.reverse_wraparound = on,
            66 => self.screen_modes.application_keypad = on,
            9 | 1000 | 1002 | 1003 => {
                mouse.tracking = match (on, mode) {
                    (false, _) => MouseTracking::Off,
                    (true, 9) => MouseTracking::X10,
                    (true, 1000) => MouseTracking::Normal,
                    (true, 1002) => MouseTracking::ButtonEvent,
                    _ => MouseTracking::AnyEvent,
                };
            }
            1006 | 1016 => {
                mouse.encoding = match (on, mode) {
                    (false, _) => MouseEncoding::Default,
                    (true, 1006) => MouseEncoding::Sgr,
                    _ => MouseEncoding::SgrPixels,
                };
            }
            1004 => {
                self.modes.focus_reporting = on;
                // Each `?1004h` reports the focus as it stands (xterm's
                // `_reportFocus`).
                if on {
                    self.report_focus();
                }
            }
            1048 if on => self.save_cursor(),
            1048 => self.restore_cursor(),
            1049 | 47 | 1047 if on => {
                if mode == 1049 {
                    self.save_cursor();
                }
                let fill = self.pen.erased();
                self.switch_screen(|buffers| buffers.enter_alt(&fill));
            }
            1049 | 47 | 1047 => {
                self.switch_screen(|buffers| buffers.leave_alt());
                if mode == 1049 {
                    self.restore_cursor();
                }
            }
            2004 => self.modes.bracketed_paste = on,
            2026 => {
                self.modes.synchronized_output = on;
                self.opened |= on;
            }
            _ => {}
        }
    }

    /// `ESC [ I` when the terminal has the focus, `ESC [ O` when not.
    pub(super) fn report_focus(&mut self) {
        let report: &[u8] = if self.focused { b"\x1b[I" } else { b"\x1b[O" };
        self.responses.extend_from_slice(report);
    }

    /// Enters or leaves the alternate screen; a switch changes every line.
    fn switch_screen(&mut self, switch: impl FnOnce(&mut crate::buffers::Buffers)) {
        let before = self.buffers.alt_active();
        switch(&mut self.buffers);
        if self.buffers.alt_active() != before {
            self.all_changed = true;
        }
    }

    /// DECRQM's answer for a DEC private mode (`requestMode`): 0 for one
    /// xterm 5.5 does not know, 2026 included — but 2027, which this screen
    /// keeps whatever it is told.
    fn private_mode_state(&self, mode: i32) -> u8 {
        let mouse = self.modes.mouse;
        let on = match mode {
            1 => self.modes.cursor_keys_app,
            6 => self.screen_modes.origin,
            7 => self.screen_modes.wraparound,
            8 => return PERMANENTLY_SET,
            // Grapheme clusters: the screen always lays text out a cluster
            // to a cell, as wide as `width` measures it. A program told so
            // measures its rows by cluster too — by its own widths, which
            // may still differ on rare clusters. Told the mode is unknown,
            // one measures each code point on its own — an emoji with VS16
            // a column narrower than here — and its full rows overflow into
            // the next row's first columns.
            2027 => return PERMANENTLY_SET,
            9 => mouse.tracking == MouseTracking::X10,
            12 => self.cursor.blink,
            25 => !self.cursor.hidden,
            45 => self.screen_modes.reverse_wraparound,
            66 => self.screen_modes.application_keypad,
            67 | 1005 | 1015 => return PERMANENTLY_RESET,
            1000 => mouse.tracking == MouseTracking::Normal,
            1002 => mouse.tracking == MouseTracking::ButtonEvent,
            1003 => mouse.tracking == MouseTracking::AnyEvent,
            1004 => self.modes.focus_reporting,
            1006 => mouse.encoding == MouseEncoding::Sgr,
            1016 => mouse.encoding == MouseEncoding::SgrPixels,
            // xterm always answers "set" here.
            1048 => true,
            47 | 1047 | 1049 => self.buffers.alt_active(),
            2004 => self.modes.bracketed_paste,
            // 3 (DECCOLM) is behind the `windowOptions` gate, which is off.
            _ => return 0,
        };
        set_or_reset(on)
    }

    /// DSR and DECXCPR (`prefix` "?"): 5 the status, 6 the cursor position
    /// in the buffer's own coordinates (DECOM does not count), `x` past the
    /// last column while a wrap is pending.
    fn device_status(&mut self, request: i32, prefix: &str) {
        match request {
            5 => self.responses.extend_from_slice(b"\x1b[0n"),
            6 => {
                let screen = self.buffers.active();
                let reply = format!("\x1b[{prefix}{};{}R", screen.y + 1, screen.x + 1);
                self.responses.extend_from_slice(reply.as_bytes());
            }
            _ => {}
        }
    }

    /// A DCS sequence's end: DECRQSS (`requestStatusString`, registered at
    /// `InputHandler.ts:382`) answers what a setting is, framed `ESC P …
    /// ESC \`.
    fn dcs(&mut self, dcs: Dcs<'_>) {
        let DcsId::Decrqss = dcs.id;
        let screen = self.buffers.active();
        let status = match dcs.data {
            "\"q" => format!("1$r{}\"q", u8::from(self.pen.words.flags.protected())),
            "\"p" => "1$r61;1\"p".to_string(),
            "r" => format!("1$r{};{}r", screen.top + 1, screen.bottom + 1),
            "m" => "1$r0m".to_string(),
            " q" => {
                let shape = match self.cursor.shape {
                    CursorShape::Block => 2,
                    CursorShape::Underline => 4,
                    CursorShape::Bar => 6,
                };
                format!("1$r{} q", shape - u8::from(self.cursor.blink))
            }
            _ => "0$r".to_string(),
        };
        let reply = format!("\x1bP{status}\x1b\\");
        self.responses.extend_from_slice(reply.as_bytes());
    }

    /// REP: the last printed cluster again, `times` times, as it stands in
    /// its cell and through the GL set.
    fn repeat(&mut self, times: usize) {
        if self.join == 0 {
            return;
        }
        let charset = self.charsets.active();
        let screen = self.buffers.active_mut();
        let Some(cell) = screen.preceding_cluster(self.join) else {
            return;
        };
        self.repeat.clear();
        self.repeat.extend(cell.cluster().map(|c| charset.map(c)));
        let print = Print {
            pen: &self.pen,
            wraparound: self.screen_modes.wraparound,
            insert: self.screen_modes.insert,
        };
        screen.repeat(&self.repeat, times, &print, &mut self.join);
    }

    /// DECSC: the column, the screen row, the pen's words and the GL set, on
    /// the shown buffer.
    fn save_cursor(&mut self) {
        let words = self.pen.words;
        let charset = self.charsets.active();
        let screen = self.buffers.active_mut();
        screen.saved = SavedCursor {
            x: screen.x,
            row: screen.y,
            words,
            charset,
        };
    }

    /// DECRC: back to the saved place on the screen.
    fn restore_cursor(&mut self) {
        let origin = self.origin();
        let screen = self.buffers.active_mut();
        let saved = screen.saved;
        screen.x = saved.x;
        screen.y = saved.row;
        screen.restrict(origin);
        self.pen.words = saved.words;
        self.charsets.restore(saved.charset);
    }

    /// The modes `CoreService.reset` resets, which RIS and DECSTR share.
    fn reset_modes(&mut self) {
        self.screen_modes = ScreenModes::default();
        self.modes.cursor_keys_app = false;
        self.modes.bracketed_paste = false;
        self.modes.focus_reporting = false;
        self.modes.synchronized_output = false;
    }

    /// DECSTR (`softReset`).
    fn soft_reset(&mut self) {
        self.cursor.hidden = false;
        self.pen = Pen::default();
        self.reset_modes();
        self.charsets = Default::default();
        let screen = self.buffers.active_mut();
        screen.top = 0;
        screen.bottom = screen.rows() - 1;
        screen.saved = SavedCursor::default();
    }

    /// RIS (`fullReset`): the pen, both buffers, the charsets, the modes and
    /// the mouse. LNM, the cursor's look, the colours and the focus stay.
    fn full_reset(&mut self) {
        self.pen = Pen::default();
        self.buffers.reset();
        self.charsets = Default::default();
        self.reset_modes();
        self.modes.mouse = Default::default();
        self.mouse_reports = MouseReports::default();
        self.all_changed = true;
    }
}
