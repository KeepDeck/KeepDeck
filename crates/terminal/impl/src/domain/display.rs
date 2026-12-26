//! What the terminal needs from a display: somewhere the page's layout of the
//! terminal views goes on screen and each view shows its latest Frame. The
//! feature depends on this port, not on a platform: on macOS the display
//! below the page implements it.

use std::sync::Arc;
use std::time::Duration;

use keepdeck_lifecycle_api::SessionId;
use keepdeck_terminal_api::CellFacts;
use keepdeck_vt::{LineNo, RowId};
use serde::Serialize;
use ts_rs::TS;

use super::epochs::CommitSync;
use super::frame::{Frame, Thumb};
use super::layout::{Layout, ViewId};
use super::metrics::CellMetrics;
use super::views::Metrics;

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

    /// `frame`, made from `source`, is `view`'s latest: drawn if it differs
    /// from the one the view shows. The source alone draws nothing anew.
    fn show(&self, view: ViewId, frame: Arc<Frame>, source: FrameSource);

    /// `view` is gone: its Frame is forgotten and its panes go.
    fn release(&self, view: ViewId);

    /// The page let `view` go, in the layout placed last: its Frame is
    /// forgotten at once, and its panes go in the commit that places a
    /// layout that no longer lists it — as a hidden view's do — so its hole
    /// is never shown empty while the page still shows it.
    fn forget(&self, view: ViewId);

    /// What `view`'s hole was last drawn with: none before its first draw,
    /// and once the hole has no pane or the view's Frame is forgotten. A
    /// Frame shown and not drawn yet changes nothing here, unless it equals
    /// what the hole shows: then it is told, with its source. It answers at
    /// once, from what the render thread left.
    fn drawn(&self, view: ViewId) -> Option<Drawn>;
}

/// A Frame as it was drawn — a gliding one, its cut then — and what it was
/// made from. The two always go together.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub frame: Arc<Frame>,
    pub source: FrameSource,
}

/// What a Frame was made from, told beside it: two equal Frames are drawn
/// once, whatever each was made from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSource {
    /// The terminal it shows.
    pub session: SessionId,
    /// The revision of that terminal's screen its rows were read at.
    pub revision: u64,
    /// The buffer they were read in, the main one or the alternate, told
    /// apart from the same one before a switch.
    pub buffer: u64,
    /// The first live line when this view clipped wider terminal rows.
    /// A later resize or scroll cannot reveal how those rows were drawn.
    pub cut_from: Option<LineNo>,
    /// The width of the view it was made for, in cells.
    pub cols: u16,
    /// That view's height, in rows: the Frame has fewer when fewer are held.
    pub rows: u16,
    /// The cell and the scale it was made at.
    pub metrics: Option<Metrics>,
}

impl Drawn {
    /// Whether its scrollbar has a thumb, faded or not.
    pub fn has_thumb(&self) -> bool {
        self.frame.bar.thumb.is_some()
    }
}

/// The thumb of a Frame as it was drawn, with where the Frame stood then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnThumb {
    /// Its place as fractions of the height of `rows` rows; drawn only if it
    /// is `shown`.
    pub thumb: Thumb,
    /// The rows of the grid it was drawn along.
    pub rows: u16,
    /// The first row drawn.
    pub top: RowId,
    /// Where that row starts in its line, in cells.
    pub start: u32,
    /// How far that row was drawn above the pane's top edge, physical px.
    pub offset_px: f32,
    pub source: FrameSource,
}

impl DrawnThumb {
    /// The thumb `drawn` has; none without one, or without a row to say
    /// where the Frame stands.
    pub fn of(drawn: &Drawn) -> Option<DrawnThumb> {
        let Drawn { frame, source } = drawn;
        let top = frame.rows.first()?;
        frame.bar.thumb.map(|thumb| DrawnThumb {
            thumb,
            rows: frame.grid().rows,
            top: top.id,
            start: top.start,
            offset_px: frame.offset_px,
            source: *source,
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
