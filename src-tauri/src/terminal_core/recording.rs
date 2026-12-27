//! A window whose display records what it is told, for the core's tests and
//! the host harness, which says it on its pipe: it attaches at once, at the
//! claim's text, says what a display says of itself at attach, and hands on
//! every call of its port, in order.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use keepdeck_terminal::domain::display::{
    DisplayFact, Drawn, FrameSource, ScrollerStyle, TerminalDisplay,
};
use keepdeck_terminal::domain::frame::{CellText, Frame};
use keepdeck_terminal::domain::layout::{Layout, ViewId};
use keepdeck_terminal::domain::metrics::{CellMetrics, TextSize};
use keepdeck_terminal::infrastructure::terminals::Terminals;

use super::lock;
use super::window::{WindowDisplay, WindowFacts};

/// What the recording window was told, in order.
pub enum Told {
    /// Its display attached, at `text`.
    Attached(TextSize),
    Connect,
    Place(Layout),
    Show(ViewId, Arc<Frame>),
    Release(ViewId),
    Forget(ViewId),
}

/// The scale the recording display says its window is at.
pub const SCALE: f64 = 2.0;

/// The cell the recording display says it measures, in physical px.
pub const CELL: CellMetrics = CellMetrics {
    width: 16,
    height: 32,
};

type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// A window whose display tells `tell` everything it is told.
pub struct RecordingWindow(Tell);

impl RecordingWindow {
    pub fn new(tell: impl Fn(Told) + Send + Sync + 'static) -> RecordingWindow {
        RecordingWindow(Arc::new(tell))
    }
}

impl WindowDisplay for RecordingWindow {
    /// Attached, and then what a display says at attach: the page shows it
    /// through, its scale, its cell, overlay scrollers.
    fn attach(
        &self,
        text: TextSize,
        told: WindowFacts,
        _: &Arc<Terminals>,
    ) -> Option<Arc<dyn TerminalDisplay>> {
        (self.0)(Told::Attached(text));
        told.transparency(true);
        told.display(DisplayFact::Scale(SCALE));
        told.display(DisplayFact::CellMetrics(CELL));
        told.display(DisplayFact::ScrollerStyle(ScrollerStyle::Overlay));
        Some(Arc::new(Recording {
            tell: Arc::clone(&self.0),
            drawn: Mutex::default(),
        }))
    }
}

/// The recording window's display. It draws each Frame as it is shown one,
/// whole: the time a real display takes until its next refresh, a glide's
/// cut then, and a hidden view's lack of panes are not here.
struct Recording {
    tell: Tell,
    /// The last Frame each view was shown, until it is forgotten.
    drawn: Mutex<BTreeMap<ViewId, Drawn>>,
}

impl TerminalDisplay for Recording {
    fn connect(&self) {
        lock(&self.drawn).clear();
        (self.tell)(Told::Connect);
    }

    fn place(&self, layout: Layout) {
        (self.tell)(Told::Place(layout));
    }

    fn show(&self, view: ViewId, frame: Arc<Frame>, source: FrameSource) {
        let drawn = Drawn {
            frame: Arc::clone(&frame),
            source,
        };
        lock(&self.drawn).insert(view, drawn);
        (self.tell)(Told::Show(view, frame));
    }

    fn release(&self, view: ViewId) {
        lock(&self.drawn).remove(&view);
        (self.tell)(Told::Release(view));
    }

    fn forget(&self, view: ViewId) {
        lock(&self.drawn).remove(&view);
        (self.tell)(Told::Forget(view));
    }

    fn drawn(&self, view: ViewId) -> Option<Drawn> {
        lock(&self.drawn).get(&view).cloned()
    }
}

/// A Frame's rows as text, each without its trailing blanks, and none of
/// the blank rows at its foot.
pub fn text(frame: &Frame) -> String {
    let rows: Vec<String> = frame
        .rows
        .iter()
        .map(|row| {
            let cells: String = row
                .cells
                .iter()
                .map(|cell| match &cell.text {
                    CellText::Blank => " ".to_string(),
                    CellText::Char(c) => c.to_string(),
                    CellText::Cluster(cluster) => cluster.to_string(),
                })
                .collect();
            cells.trim_end().to_string()
        })
        .collect();
    rows.join("\n").trim_end().to_string()
}
