//! The window's phase as the page reads it, in the machine's own terms:
//! whether the window is settled, which settled window it is, and the size
//! of the part of its web view the page is laid out in.

use serde::Serialize;
use ts_rs::TS;

use super::frame::Size;

/// The window's phase.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "window/")]
pub struct WindowPhase {
    /// The window has been quiet since it last changed.
    pub settled: bool,
    /// How many times the window has settled: what is measured in a settled
    /// window is named by its number.
    pub n: u32,
    /// The part of the window's web view its page is laid out in, in
    /// points, as last read; none before the window is built.
    pub view: Option<Size>,
}
