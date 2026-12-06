//! Each parser action applied as xterm's `InputHandler` applies it
//! (`common/InputHandler.ts`). A sequence is matched by its prefix, its
//! intermediates and its final together, and only the ones xterm registers
//! do anything: any other changes nothing.

use super::State;
use crate::charset::Charset;
use crate::modes::ScreenModes;
use crate::parser::{ident, Action, Params};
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
const SL: u32 = ident(b" ", b'@');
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
const ED: u32 = ident(b"", b'J');
const DECSED: u32 = ident(b"?", b'J');
const EL: u32 = ident(b"", b'K');
const DECSEL: u32 = ident(b"?", b'K');
const IL: u32 = ident(b"", b'L');
const DL: u32 = ident(b"", b'M');
const DCH: u32 = ident(b"", b'P');
const SU: u32 = ident(b"", b'S');
const SD: u32 = ident(b"", b'T');
const ECH: u32 = ident(b"", b'X');
const CBT: u32 = ident(b"", b'Z');
const HPA: u32 = ident(b"", b'`');
const HPR: u32 = ident(b"", b'a');
const REP: u32 = ident(b"", b'b');
const DA1: u32 = ident(b"", b'c');
const VPA: u32 = ident(b"", b'd');
const VPR: u32 = ident(b"", b'e');
const HVP: u32 = ident(b"", b'f');
const TBC: u32 = ident(b"", b'g');
const SM: u32 = ident(b"", b'h');
const DECSET: u32 = ident(b"?", b'h');
const RM: u32 = ident(b"", b'l');
const DECRST: u32 = ident(b"?", b'l');
const SGR: u32 = ident(b"", b'm');
const DSR: u32 = ident(b"", b'n');
const DECSTR: u32 = ident(b"!", b'p');
const DECSCUSR: u32 = ident(b" ", b'q');
const DECSTBM: u32 = ident(b"", b'r');
const SCOSC: u32 = ident(b"", b's');
const SCORC: u32 = ident(b"", b'u');
const DECIC: u32 = ident(b"'", b'}');
const DECDC: u32 = ident(b"'", b'~');
const DECSCA: u32 = ident(b"\"", b'q');
const DECRQM_ANSI: u32 = ident(b"$", b'p');
const DECRQM: u32 = ident(b"?$", b'p');

// The ESC sequences xterm registers (`InputHandler.ts:337-367`).
const DECSC: u32 = ident(b"", b'7');
const DECRC: u32 = ident(b"", b'8');
const ESC_IND: u32 = ident(b"", b'D');
const ESC_NEL: u32 = ident(b"", b'E');
const ESC_HTS: u32 = ident(b"", b'H');
const RI: u32 = ident(b"", b'M');
const DECKPAM: u32 = ident(b"", b'=');
const DECKPNM: u32 = ident(b"", b'>');
const RIS: u32 = ident(b"", b'c');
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

/// The OSC that sets a hyperlink.
const OSC_HYPERLINK: u32 = 8;

/// A count parameter: 0 or missing is 1 (`params[0] || 1`).
fn count(param: i32) -> i64 {
    i64::from(param.max(1))
}

/// A DECRQM answer: 1 set, 2 reset.
fn set_or_reset(on: bool) -> u8 {
    if on {
        1
    } else {
        2
    }
}

impl State {
    pub(super) fn apply(&mut self, action: Action<'_>) {
        match action {
            Action::Print(chars) => self.print(chars),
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
            Action::DcsUnhook => self.join = 0,
            Action::OscEnd(osc) => {
                if let Some(osc) = osc {
                    if osc.id == OSC_HYPERLINK {
                        self.pen.hyperlink(osc.data);
                    }
                }
                self.join = 0;
            }
        }
    }

    fn screen(&mut self) -> &mut Screen {
        self.buffers.active_mut()
    }

    fn origin(&self) -> bool {
        self.screen_modes.origin
    }

    /// A run of printed code points, each mapped through the GL set.
    fn print(&mut self, chars: &[char]) {
        let charset = self.charsets.active();
        let print = Print {
            pen: &self.pen,
            wraparound: self.screen_modes.wraparound,
            insert: self.screen_modes.insert,
        };
        let screen = self.buffers.active_mut();
        screen.begin_print(&self.pen);
        for &c in chars {
            screen.print(charset.map(c), &print, &mut self.join);
        }
        screen.end_print(&self.pen);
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
            DSR => self.device_status(p0),
            DA1 => {
                if params.len() <= 1 && p0 == 0 {
                    self.responses.extend_from_slice(b"\x1b[?6c");
                }
            }
            DECRQM_ANSI => {
                let state = match p0 {
                    2 => 4,
                    4 => set_or_reset(self.screen_modes.insert),
                    12 => 3,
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
            1004 => self.modes.focus_reporting = on,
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
            2026 => self.modes.synchronized_output = on,
            _ => {}
        }
    }

    /// Enters or leaves the alternate screen; a switch changes every line.
    fn switch_screen(&mut self, switch: impl FnOnce(&mut crate::buffers::Buffers)) {
        let before = self.buffers.alt_active();
        switch(&mut self.buffers);
        if self.buffers.alt_active() != before {
            self.all_changed = true;
        }
    }

    /// DECRQM's answer for a DEC private mode: 0 for one not reported.
    fn private_mode_state(&self, mode: i32) -> u8 {
        let on = match mode {
            1 => self.modes.cursor_keys_app,
            6 => self.screen_modes.origin,
            7 => self.screen_modes.wraparound,
            25 => !self.cursor.hidden,
            1004 => self.modes.focus_reporting,
            2004 => self.modes.bracketed_paste,
            2026 => self.modes.synchronized_output,
            _ => return 0,
        };
        set_or_reset(on)
    }

    /// DSR: 5 the status, 6 the cursor position.
    fn device_status(&mut self, request: i32) {
        match request {
            5 => self.responses.extend_from_slice(b"\x1b[0n"),
            6 => {
                let screen = self.buffers.active();
                let reply = format!("\x1b[{};{}R", screen.y + 1, screen.x + 1);
                self.responses.extend_from_slice(reply.as_bytes());
            }
            _ => {}
        }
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

    /// DECSC (`saveCursor`): the column, the held line, the pen's words and
    /// the GL set, on the shown buffer.
    fn save_cursor(&mut self) {
        let words = self.pen.words;
        let charset = self.charsets.active();
        let screen = self.buffers.active_mut();
        screen.saved = SavedCursor {
            x: screen.x,
            line: screen.history() + screen.y,
            words,
            charset,
        };
    }

    /// DECRC (`restoreCursor`).
    fn restore_cursor(&mut self) {
        let origin = self.origin();
        let screen = self.buffers.active_mut();
        let saved = screen.saved;
        screen.x = saved.x;
        screen.y = saved.line.saturating_sub(screen.history());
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
        screen.saved = SavedCursor {
            line: screen.history(),
            ..SavedCursor::default()
        };
    }

    /// RIS (`fullReset`): the pen, both buffers, the charsets, the modes and
    /// the mouse. LNM, the cursor's look and the colours stay.
    fn full_reset(&mut self) {
        self.pen = Pen::default();
        self.buffers.reset();
        self.charsets = Default::default();
        self.reset_modes();
        self.modes.mouse = Default::default();
        self.all_changed = true;
    }
}
