//! The app's terminal engine, as the PTY feature sees it: the screens a Pane
//! session's output is drawn on. One for the app, managed; the spawn door
//! hands it to the PTY feature as its `Screens`.

use keepdeck_lifecycle_api::SessionId;
use keepdeck_pty_sessions::domain::screens::{NoScreen, Screens};

/// The app's terminal engine. It holds no window's screens yet, so it opens
/// none: a Pane session is refused, and its process stopped.
#[derive(Clone, Default)]
pub struct TerminalCore {}

impl Screens for TerminalCore {
    fn open(&self, _session: SessionId, _cols: u16, _rows: u16) -> Result<(), NoScreen> {
        Err(NoScreen)
    }

    // A refused session gives no output and no end to tell.
    fn output(&self, _session: SessionId, _bytes: Vec<u8>) {}

    fn exited(&self, _session: SessionId) {}
}
