//! What the terminal needs from a display: somewhere the page's layout of the
//! terminal views goes on screen and each view shows its latest Frame. The
//! feature depends on this port, not on a platform: on macOS the display
//! below the page implements it.

use std::sync::Arc;
use std::time::Duration;

use keepdeck_terminal_api::CellFacts;
use serde::Serialize;
use ts_rs::TS;

use super::epochs::CommitSync;
use super::frame::{Frame, GlideCut, Thumb};
use super::layout::{Layout, ViewId};
use super::metrics::CellMetrics;

/// A display of terminal views. Any thread may call it; the calls take effect
/// in the order they were made.
///
/// A display's refreshes, each a [`FrameTick`], drive the drawing of its
/// views. What else comes back from it is a [`DisplayFact`]; a platform's
/// display may tell more of its own beside them.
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

    /// The page let `view` go, in the layout placed last: its Frame is
    /// forgotten at once, and its panes go in the commit that places a
    /// layout that no longer lists it — as a hidden view's do — so its hole
    /// is never shown empty while the page still shows it.
    fn forget(&self, view: ViewId);

    /// The thumb `view`'s hole was last drawn with: none before its first
    /// draw, after one without a thumb, and once the hole has no pane or
    /// the view's Frame is forgotten. A Frame shown and not drawn yet
    /// changes nothing here. It answers at once, from what the last draw
    /// left.
    fn drawn(&self, view: ViewId) -> Option<DrawnThumb>;
}

/// The thumb of a Frame as it was drawn: a gliding one's, where its cut put
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnThumb {
    /// Its place as fractions of the height of `rows` rows; drawn only if it
    /// is `shown`.
    pub thumb: Thumb,
    /// The rows of the grid it was drawn along.
    pub rows: u16,
    /// The moment of the glide it was drawn at; none when the Frame stood
    /// still.
    pub glide: Option<GlideCut>,
}

impl DrawnThumb {
    /// The thumb of `frame`, drawn as it is, cut from a glide at `glide`;
    /// none without one.
    pub fn of(frame: &Frame, glide: Option<GlideCut>) -> Option<DrawnThumb> {
        frame.bar.thumb.map(|thumb| DrawnThumb {
            thumb,
            rows: frame.grid().rows,
            glide,
        })
    }
}

/// One refresh of the display: `at` is when the frame drawn for it shows,
/// on the clock the system's input events are stamped with — the time since
/// the machine started, not counting sleep. What a view shows at a time is
/// drawn for the refresh of that time. None yet is the machine's start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTick {
    pub at: Duration,
}

/// What a display tells of itself, as codes: whichever platform it is on,
/// the same ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DisplayFact {
    /// The cell of its face at its scale, in physical px: when first known,
    /// and after each [`DisplayFact::Scale`] while it can still draw.
    CellMetrics(CellMetrics),
    /// Its window's scale: when first known, and on each change.
    Scale(f64),
    /// Whether no part of its window shows on any screen: when first known,
    /// and on each change. Nothing is drawn while it is hidden.
    Occlusion(bool),
    /// How the system shows scrollbars: when first known, and whenever the
    /// user's setting changes.
    ScrollerStyle(ScrollerStyle),
    /// How the page's layouts are placed, on each change.
    CommitSync(CommitSync),
    /// The device it draws with was lost: it draws again once it has built
    /// what draws anew, or no more.
    DeviceLost,
}

/// How the system shows scrollbars, as the user set it: what a view's
/// scrollbar follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum ScrollerStyle {
    /// Over the content, and only while it scrolls.
    Overlay,
    /// Beside the content, always.
    Legacy,
}

impl ScrollerStyle {
    /// The width, in CSS px, the scrollbar takes beside a view's grid: none
    /// over the content; beside it, what xterm 5.5 reserves.
    pub fn track(self) -> f64 {
        match self {
            ScrollerStyle::Overlay => 0.0,
            ScrollerStyle::Legacy => 15.0,
        }
    }
}

/// What a hole's cells are counted with, as the display tells it: its
/// `cell` at the `scale` it was measured at, and the track the scrollbar of
/// its `style` takes beside the grid. The views count their holes with it,
/// and the deck's arrangement a tile's first size: one reading of the same
/// facts for both.
pub fn cell_facts(cell: CellMetrics, scale: f64, style: ScrollerStyle) -> CellFacts {
    CellFacts {
        cell,
        scale,
        track: style.track(),
    }
}
