//! What the terminal needs from a display: somewhere the page's layout of the
//! terminal views goes on screen and each view shows its latest Frame. The
//! feature depends on this port, not on a platform: on macOS the display
//! below the page implements it.

use std::sync::Arc;
use std::time::Duration;

use super::frame::Frame;
use super::layout::{Layout, ViewId};

/// A display of terminal views. Any thread may call it; the calls take effect
/// in the order they were made.
///
/// A display's refreshes, each a [`FrameTick`], drive the drawing of its
/// views. What else comes back from it goes out as its implementation's own
/// facts, each when it is first known and on each change: the cell of its
/// face and its scale, whether its window is hidden, the system's
/// [`ScrollerStyle`], a lost device, and how layouts are placed.
pub trait TerminalDisplay: Send + Sync {
    /// A new page life: its layouts' epochs start anew, wherever its page
    /// starts them, and every view's Frame is forgotten — a Frame shown
    /// after is its view's first.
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

/// One refresh of the display: `at` is when the frame drawn for it shows,
/// on the clock the system's input events are stamped with — the time since
/// the machine started, not counting sleep. What a view shows at a time is
/// drawn for the refresh of that time. None yet is the machine's start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTick {
    pub at: Duration,
}

/// How the system shows scrollbars, as the user set it: what a view's
/// scrollbar follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollerStyle {
    /// Over the content, and only while it scrolls.
    Overlay,
    /// Beside the content, always.
    Legacy,
}
