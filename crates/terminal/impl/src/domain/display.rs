//! What the terminal needs from a display: somewhere the page's layout of the
//! terminal views goes on screen and each view shows its latest Frame. The
//! feature depends on this port, not on a platform: on macOS the display
//! below the page implements it, and the terminals' surface
//! ([`crate::infrastructure::surface`]) calls it.

use std::sync::Arc;

use super::frame::Frame;
use super::layout::{Layout, ViewId};

/// A display of terminal views. Any thread may call it; the calls take effect
/// in the order they were made.
pub trait TerminalDisplay: Send + Sync {
    /// A new page life: its layouts' epochs start anew, wherever its page
    /// starts them.
    fn connect(&self);

    /// The page's layout of one epoch: every view it lists shown at its hole
    /// (and its ghost), every other view hidden.
    fn place(&self, layout: Layout);

    /// `frame` is `view`'s latest: drawn if it differs from the one the view
    /// shows.
    fn show(&self, view: ViewId, frame: Arc<Frame>);

    /// `view` is gone: its Frame is forgotten and its panes go.
    fn release(&self, view: ViewId);
}
