//! The core as the PTY feature's `Screens`: a Pane session's screen is a
//! terminal of the window's, its PTY written through the feature's door as
//! the session's one writer, the core.

use keepdeck_lifecycle_api::SessionId;
use keepdeck_pty_sessions::domain::mode::Writer;
use keepdeck_pty_sessions::domain::screens::{NoScreen, Screens};
use keepdeck_terminal::domain::terminal::Grid;
use keepdeck_terminal::infrastructure::terminals::OrderedWrite;

use super::TerminalCore;

impl Screens for TerminalCore {
    /// The session's terminal, opened at its first size with an ordered
    /// write over the PTY feature's doors. No window's terminals — no page
    /// has claimed them — or no thread for its writer or its feeder: no
    /// screen.
    fn open(&self, session: SessionId, cols: u16, rows: u16) -> Result<(), NoScreen> {
        let terminals = self.terminals().ok_or(NoScreen)?;
        let (writes, sizes) = (self.sessions.clone(), self.sessions.clone());
        // A write or a size the door refuses — the program has ended — has
        // nobody to go to.
        let pty = OrderedWrite::new(
            move |bytes: &[u8]| {
                let _ = writes.write(session, bytes, Writer::Core);
            },
            move |grid: Grid| {
                let _ = sizes.resize(session, grid.cols, grid.rows, Writer::Core);
            },
        )
        .map_err(|_| NoScreen)?;
        terminals
            .open(session, Grid { cols, rows }, Box::new(pty))
            .map_err(|_| NoScreen)
    }

    /// May wait while the terminal's feeder is behind: the session's reader
    /// waits with it, and its program.
    fn output(&self, session: SessionId, bytes: Vec<u8>) {
        if let Some(terminals) = self.terminals() {
            terminals.output(session, bytes);
        }
    }

    fn release(&self, session: SessionId) {
        TerminalCore::release(self, session);
    }

    fn exited(&self, session: SessionId) {
        if let Some(terminals) = self.terminals() {
            terminals.exited(session);
        }
    }
}
