//! The main and the alternate buffer and which one is shown, as xterm's
//! `BufferSet` keeps them (`common/buffer/BufferSet.ts`).

#[cfg(test)]
mod check;
#[cfg(test)]
mod tests;

use crate::screen::Screen;
use crate::{Cell, LineNo, Shift};

pub(crate) struct Buffers {
    main: Screen,
    alt: Screen,
    alt_active: bool,
}

impl Buffers {
    pub(crate) fn new(cols: usize, rows: usize, limit: usize) -> Self {
        Self {
            main: Screen::main(cols, rows, limit),
            alt: Screen::alt(cols, rows),
            alt_active: false,
        }
    }

    pub(crate) fn active(&self) -> &Screen {
        if self.alt_active {
            &self.alt
        } else {
            &self.main
        }
    }

    pub(crate) fn active_mut(&mut self) -> &mut Screen {
        if self.alt_active {
            &mut self.alt
        } else {
            &mut self.main
        }
    }

    pub(crate) fn alt_active(&self) -> bool {
        self.alt_active
    }

    /// The main buffer, whichever is shown: its history.
    pub(crate) fn main(&self) -> &Screen {
        &self.main
    }

    /// The main buffer, whichever is shown: its history.
    pub(crate) fn main_mut(&mut self) -> &mut Screen {
        &mut self.main
    }

    /// The alternate buffer's rows sit on the main screen's lines: they are
    /// numbered from the line holding the main screen's first row.
    fn follow_main(&mut self) {
        let line = self.main.screen_line();
        self.alt.set_base(line);
    }

    /// Shows the alternate buffer (`activateAltBuffer`): its rows blank in
    /// `fill`, its cursor where the main one is. Nothing happens when it is
    /// already shown.
    pub(crate) fn enter_alt(&mut self, fill: &Cell) {
        if self.alt_active {
            return;
        }
        self.alt.fill_screen(fill);
        self.follow_main();
        self.alt.x = self.main.x;
        self.alt.y = self.main.y;
        self.alt_active = true;
    }

    /// Shows the main buffer (`activateNormalBuffer`): its cursor where the
    /// alternate one was, and the alternate buffer cleared (`Buffer.clear`).
    /// Nothing happens when it is already shown.
    pub(crate) fn leave_alt(&mut self) {
        if !self.alt_active {
            return;
        }
        self.main.x = self.alt.x;
        self.main.y = self.alt.y;
        self.alt.clear(&Cell::default());
        self.alt_active = false;
    }

    /// Resizes both buffers, whichever is shown, then sets up their tab
    /// stops (`BufferSet.resize`).
    pub(crate) fn resize(&mut self, cols: usize, rows: usize) {
        self.main.resize(cols, rows);
        self.alt.resize(cols, rows);
        self.main.extend_tabs();
        self.alt.extend_tabs();
        self.follow_main();
    }

    /// Ends a frame on the main buffer (`Screen::close_frame`): its
    /// history's windows go with it, for the views drawn after to show
    /// theirs again.
    pub(crate) fn close_frame(&mut self) {
        self.main.close_frame();
        self.main.forget_windows();
        self.follow_main();
    }

    /// RIS (`BufferSet.reset`): both buffers as new and the main one shown.
    /// The main history is set aside as ED3 sets it, so no line number is
    /// used again and the program's reprint keeps the numbers it had.
    pub(crate) fn reset(&mut self) {
        for screen in [&mut self.main, &mut self.alt] {
            screen.clear_history();
            screen.clear(&Cell::default());
            screen.saved = Default::default();
        }
        self.alt_active = false;
    }

    /// The shown buffer's changed lines since the last take; returns whether
    /// every held line counts as changed.
    pub(crate) fn take_changes(&mut self, lines: &mut Vec<LineNo>) -> bool {
        self.active_mut().take_changes(lines)
    }

    /// The shown buffer's shifts since the last take. The main one's go with
    /// it while the alternate one is shown: whoever sees that keeps no place
    /// of the main one's.
    pub(crate) fn take_shifts(&mut self) -> Vec<Shift> {
        let shifts = self.main.take_shifts();
        if self.alt_active {
            Vec::new()
        } else {
            shifts
        }
    }
}
