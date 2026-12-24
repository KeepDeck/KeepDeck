//! The window's display, as the core meets it: how it is attached under the
//! page ([`WindowDisplay`]), and what it says of itself, routed
//! ([`WindowFacts`]) — its cell and scale, and the scroller style, to the
//! terminals' views, what a hole's cells are counted with to where the core
//! was told to send it, and what the page reads to the page that claimed
//! last, kept so that each later page life hears it as it stands: the
//! display tells each only once, and on change. It decides nothing.

use std::sync::{Arc, Mutex};

use keepdeck_terminal::domain::display::{cell_facts, DisplayFact, ScrollerStyle, TerminalDisplay};
use keepdeck_terminal::domain::metrics::{CellMetrics, TextSize};
use keepdeck_terminal::infrastructure::terminals::Terminals;

use super::{lock, CellSink, FactSink, TerminalFact};

/// How the window's display is attached under its page.
pub trait WindowDisplay: Send + Sync {
    /// The window's display under the page, its text at `text`: its port,
    /// or none — the code why is logged. What it says of itself goes to
    /// `told`, and the window's scroll events to `terminals`.
    fn attach(
        &self,
        text: TextSize,
        told: WindowFacts,
        terminals: &Arc<Terminals>,
    ) -> Option<Arc<dyn TerminalDisplay>>;
}

/// The window of a platform with no display below its page: none is
/// attached, and the terminals' Frames go nowhere.
#[cfg(not(target_os = "macos"))]
pub struct NoDisplay;

#[cfg(not(target_os = "macos"))]
impl WindowDisplay for NoDisplay {
    fn attach(
        &self,
        _: TextSize,
        _: WindowFacts,
        _: &Arc<Terminals>,
    ) -> Option<Arc<dyn TerminalDisplay>> {
        None
    }
}

/// What the display said that the page reads, as it stands.
#[derive(Clone, Copy, Default)]
struct Kept {
    transparency: Option<bool>,
    scale: Option<f64>,
    cell: Option<CellMetrics>,
    scroller: Option<ScrollerStyle>,
}

/// Where what the window's display says goes. Any thread may tell it; it
/// never takes the core's own lock, so the display may tell it while it is
/// attached, inside a claim. Cheap to clone: every clone is the same.
/// Off macOS only the tests' display and the host harness's tell it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone)]
pub struct WindowFacts {
    /// The channel of the page life that claimed last.
    facts: Arc<Mutex<FactSink>>,
    terminals: Arc<Terminals>,
    /// Where what a hole's cells are counted with goes.
    cell_to: Arc<CellSink>,
    /// Held while a fact is told, so the page hears them in the order they
    /// were kept.
    kept: Arc<Mutex<Kept>>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl WindowFacts {
    pub(super) fn new(
        facts: Arc<Mutex<FactSink>>,
        terminals: Arc<Terminals>,
        cell_to: Arc<CellSink>,
    ) -> WindowFacts {
        WindowFacts {
            facts,
            terminals,
            cell_to,
            kept: Arc::default(),
        }
    }

    /// Whether the page lets the display show through it.
    pub fn transparency(&self, on: bool) {
        let mut kept = lock(&self.kept);
        kept.transparency = Some(on);
        self.tell(TerminalFact::Transparency { on });
    }

    /// What the display says of itself: its cell, with the scale it was
    /// measured at, and the scroller style to the terminals' views; the
    /// same, read as what a hole's cells are counted with, to where the
    /// core sends it, once all three are known — in the same call, so a
    /// fact said inside a claim is sent before the claim answers; its
    /// scale, its cell and the scroller style, with the track it takes, to
    /// the page. Whether it shows, how layouts are placed and a lost device
    /// are the display's own, and its log's.
    pub fn display(&self, fact: DisplayFact) {
        let mut kept = lock(&self.kept);
        match fact {
            DisplayFact::Scale(scale) => {
                kept.scale = Some(scale);
                self.tell(TerminalFact::Scale { scale });
            }
            DisplayFact::CellMetrics(cell) => {
                kept.cell = Some(cell);
                if let Some(scale) = kept.scale {
                    self.terminals.metrics(cell, scale);
                    if let Some(style) = kept.scroller {
                        (self.cell_to)(cell_facts(cell, scale, style));
                    }
                }
                self.tell(TerminalFact::CellMetrics { cell });
            }
            DisplayFact::ScrollerStyle(style) => {
                kept.scroller = Some(style);
                self.terminals.scroller(style);
                if let (Some(cell), Some(scale)) = (kept.cell, kept.scale) {
                    (self.cell_to)(cell_facts(cell, scale, style));
                }
                self.tell(scroller_style(style));
            }
            DisplayFact::Occlusion(_) | DisplayFact::CommitSync(_) | DisplayFact::DeviceLost => {}
        }
    }

    /// What the display said that the page reads, as it stands, to the
    /// page that claimed last: the transparency, the scale, the cell and
    /// the scroller style, in that order.
    pub(super) fn replay(&self) {
        let kept = lock(&self.kept);
        let Kept {
            transparency,
            scale,
            cell,
            scroller,
        } = *kept;
        let facts = [
            transparency.map(|on| TerminalFact::Transparency { on }),
            scale.map(|scale| TerminalFact::Scale { scale }),
            cell.map(|cell| TerminalFact::CellMetrics { cell }),
            scroller.map(scroller_style),
        ];
        for fact in facts.into_iter().flatten() {
            self.tell(fact);
        }
    }

    fn tell(&self, fact: TerminalFact) {
        (lock(&self.facts))(fact);
    }
}

/// The scroller style as the page hears it: with the width its scrollbar
/// takes beside a view's grid.
fn scroller_style(style: ScrollerStyle) -> TerminalFact {
    TerminalFact::ScrollerStyle {
        style,
        track: style.track(),
    }
}
