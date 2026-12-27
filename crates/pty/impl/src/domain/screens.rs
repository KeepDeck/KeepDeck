//! Where a Pane session's output goes: a screen of the app's own terminal
//! engine. A port — the feature knows no engine; whoever builds the app
//! implements it with one.

use keepdeck_lifecycle_api::SessionId;

/// The screens a Pane session's output is drawn on.
pub trait Screens: Send + Sync {
    /// Open `session`'s screen at its first size, before any of its output.
    /// Refused, the spawn door stops the process it started.
    fn open(&self, session: SessionId, cols: u16, rows: u16) -> Result<(), NoScreen>;
    /// The bytes the session's program wrote, in order. May wait while the
    /// screen is behind: the session's reader waits with it, and the program.
    fn output(&self, session: SessionId, bytes: Vec<u8>);
    /// The program ended, after all its output.
    fn exited(&self, session: SessionId);
    /// The caller never received this terminal. Free its resources even
    /// if its page is still active and would normally keep the history.
    fn release(&self, _session: SessionId) {}
}

/// No screen to open: a Pane session needs one, and there is none yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoScreen;
