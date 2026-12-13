//! What the window needs from the world, in its own words: the machine asks
//! for each as an effect, and its handler carries the effect out through
//! these ports.

use super::frame::Frame;

/// The app's window.
///
/// Neither call blocks: the window answers the machine with events, told
/// by the glue.
pub trait WindowControl: Send + Sync + 'static {
    /// Build the app's window from `frame`, where its placement among the
    /// screens connected puts it, and show it. Once built, the window is
    /// the machine's `Built`.
    fn build(&self, frame: Frame);
    /// Turn the window to full screen.
    fn enter_fullscreen(&self);
}

/// Where the window's frame outlives the process.
///
/// Every call blocks until it has answered; the handler runs it off the
/// machine's task.
pub trait FrameStore: Send + Sync + 'static {
    /// The frame stored, or none: never stored, or not readable as one.
    fn load(&self) -> Option<Frame>;
    fn save(&self, frame: &Frame) -> Result<(), NotSaved>;
}

/// Why the store kept no frame. The world's words for it travel only as
/// data, for the log: nothing decides by them.
#[derive(Debug, PartialEq)]
pub enum NotSaved {
    /// The frame was not put in the store's form.
    NotEncoded { why: String },
    /// The store was not written.
    NotWritten { why: String },
}
