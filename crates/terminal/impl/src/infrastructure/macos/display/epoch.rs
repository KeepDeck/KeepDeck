//! When a layout is placed: in the Core Animation commit that shows its
//! epoch's marker, so a DOM hole and its pane move in one frame. Pure: the
//! marker's value, the placement and the time are handed in.
//!
//! The page writes each layout's epoch into its marker in the same frame as
//! the DOM change, and sends the layout. Before each commit the stage reads
//! the marker from WebKit's layer tree and asks [`Epochs::commit`] what that
//! commit places. A page whose marker is never found is placed on arrival,
//! after a short wait, and the display says so; a marker that vanishes in a
//! commit is a page gone (its process crashed) or a tree WebKit rebuilt, and
//! every pane hides in that very commit. A new page connects before its first
//! commit: a new page life, which hides every pane then.

use std::time::{Duration, Instant};

use super::marker::MarkerFormat;
use super::place::Placement;
use super::CommitSync;
use crate::domain::layout::Layout;

/// How long a layout waits for its marker before every layout is placed on
/// arrival.
const GIVE_UP: Duration = Duration::from_millis(100);

/// How layouts are placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// No marker found yet in this page life (or it was lost): layouts wait.
    Waiting,
    /// In the commit that shows their marker.
    Exact,
    /// When they arrive: the marker was not found in time.
    OnArrival,
}

/// The epochs of one page life.
pub(super) struct Epochs {
    format: MarkerFormat,
    /// Ascending epochs, not placed yet, with when each arrived.
    pending: Vec<(Layout, Instant)>,
    /// The last layout placed, and where.
    applied: Option<(Layout, Placement)>,
    /// The applied layout is on the stage; false after every pane was hidden
    /// for a lost marker, until it is placed again.
    placed: bool,
    /// The newest epoch the marker has shown.
    seen: Option<u64>,
    /// The marker was found in this page life.
    found: bool,
    mode: Mode,
    /// On arrival: look for the marker once after a layout arrived.
    recheck: bool,
}

/// What one commit, or one arrival, does to the stage.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Step {
    /// Every pane goes first.
    pub hide_all: bool,
    /// The panes become exactly this layout's, placed so.
    pub place: Option<(Layout, Placement)>,
    pub report: Option<CommitSync>,
}

/// What became of a layout that arrived.
#[derive(Debug, PartialEq)]
pub(super) enum Arrival {
    /// It waits for its commit.
    Queued,
    /// It is older than what is placed: never shown.
    Dropped,
    /// It is placed now.
    Now(Step),
}

impl Epochs {
    pub fn new(format: MarkerFormat) -> Epochs {
        Epochs {
            format,
            pending: Vec::new(),
            applied: None,
            placed: false,
            seen: None,
            found: false,
            mode: Mode::Waiting,
            recheck: false,
        }
    }

    /// A new page life: everything forgotten, every pane hidden; its epochs
    /// start wherever the new page starts them.
    pub fn connect(&mut self) -> Step {
        *self = Epochs::new(self.format);
        Step {
            hide_all: true,
            ..Step::default()
        }
    }

    /// `layout` arrived at `now`; `placement` is where it would go now.
    pub fn arrive(&mut self, layout: Layout, placement: Placement, now: Instant) -> Arrival {
        let epoch = layout.epoch.0;
        let newest = self.pending.last().map(|(pending, _)| pending.epoch.0);
        let placed = self.applied.as_ref().map(|(applied, _)| applied.epoch.0);
        if newest.max(placed).is_some_and(|known| epoch <= known) {
            return Arrival::Dropped;
        }
        let committed = self.mode == Mode::Exact && self.seen.is_some_and(|seen| epoch <= seen);
        if self.mode == Mode::OnArrival || committed {
            // On arrival — or its commit already happened, so this turn is
            // the earliest it can show.
            self.recheck = self.mode == Mode::OnArrival;
            self.pending.clear();
            return Arrival::Now(self.apply(layout, placement, None));
        }
        self.pending.push((layout, now));
        Arrival::Queued
    }

    /// The commit about to happen shows the marker's `marker` (None: no
    /// marker in WebKit's tree), with the viewport at `placement`.
    pub fn commit(&mut self, marker: Option<u32>, placement: Placement, now: Instant) -> Step {
        self.recheck = false;
        let mut step = match (self.mode, marker) {
            (Mode::Exact, Some(k)) => self.reached(k, placement, None),
            (Mode::Exact, None) => {
                self.pending.clear();
                self.placed = false;
                self.mode = Mode::Waiting;
                return Step {
                    hide_all: true,
                    place: None,
                    report: Some(CommitSync::Lost),
                };
            }
            (Mode::Waiting, Some(k)) => {
                self.mode = Mode::Exact;
                let refound = self.found && !self.placed;
                self.found = true;
                let step = self.reached(k, placement, Some(CommitSync::Exact));
                match (&step.place, refound, self.applied.clone()) {
                    (None, true, Some((applied, _))) => self.apply(applied, placement, step.report),
                    _ => step,
                }
            }
            (Mode::Waiting, None) => match self.pending.first() {
                Some(&(_, oldest)) if now >= oldest + GIVE_UP => {
                    let (newest, _) = self.pending.pop().expect("a pending layout");
                    self.pending.clear();
                    self.mode = Mode::OnArrival;
                    self.apply(newest, placement, Some(CommitSync::OnArrival))
                }
                _ => Step::default(),
            },
            (Mode::OnArrival, Some(k)) => {
                self.mode = Mode::Exact;
                self.found = true;
                self.reached(k, placement, Some(CommitSync::Exact))
            }
            (Mode::OnArrival, None) => Step::default(),
        };
        if step.place.is_none() && self.placed {
            if let Some((applied, before)) = &self.applied {
                if *before != placement {
                    step = self.apply(applied.clone(), placement, step.report);
                }
            }
        }
        step
    }

    /// When a waiting layout gives up on its marker.
    pub fn deadline(&self) -> Option<Instant> {
        match (self.mode, self.pending.first()) {
            (Mode::Waiting, Some(&(_, oldest))) => Some(oldest + GIVE_UP),
            _ => None,
        }
    }

    /// Nothing waits, nothing is placed and no lost layout waits for its
    /// marker: a commit has nothing to do.
    pub fn idle(&self) -> bool {
        self.pending.is_empty() && !self.placed && !self.lost()
    }

    /// Whether a commit should look for the marker in all of WebKit's tree
    /// when the one it found last is gone: while layouts wait for it, while
    /// a layout is placed by it (to see it vanish), while a lost layout waits
    /// for it, and once after each arrival on arrival.
    pub fn wants_walk(&self) -> bool {
        match self.mode {
            Mode::Waiting => !self.pending.is_empty() || self.lost(),
            Mode::Exact => !self.pending.is_empty() || self.placed,
            Mode::OnArrival => self.recheck,
        }
    }

    /// The layout on the stage, and where it is placed.
    pub fn placed(&self) -> Option<&(Layout, Placement)> {
        self.applied.as_ref().filter(|_| self.placed)
    }

    /// A layout placed in this page life was hidden for a lost marker.
    fn lost(&self) -> bool {
        self.found && !self.placed && self.applied.is_some()
    }

    /// The marker shows `k`: the newest waiting layout it reached is placed,
    /// and every older one dropped.
    fn reached(&mut self, k: u32, placement: Placement, report: Option<CommitSync>) -> Step {
        let shown = self.anchor(k);
        self.seen = Some(self.seen.map_or(shown, |seen| seen.max(shown)));
        let reached = self
            .pending
            .iter()
            .rposition(|(pending, _)| pending.epoch.0 <= shown);
        match reached {
            Some(at) => {
                let (layout, _) = self
                    .pending
                    .drain(..=at)
                    .next_back()
                    .expect("a reached layout");
                self.apply(layout, placement, report)
            }
            None => Step {
                report,
                ..Step::default()
            },
        }
    }

    /// The absolute epoch the marker's `k` stands for: the one nearest the
    /// newest known epoch, within half a period either way.
    fn anchor(&self, k: u32) -> u64 {
        let newest = self
            .pending
            .last()
            .map(|(pending, _)| pending.epoch.0)
            .or(self.applied.as_ref().map(|(applied, _)| applied.epoch.0));
        let Some(newest) = newest else {
            return u64::from(k);
        };
        let period = i64::from(self.format.period);
        let mut ahead =
            (i64::from(k) - (newest % u64::from(self.format.period)) as i64).rem_euclid(period);
        if ahead >= period / 2 {
            ahead -= period;
        }
        newest.saturating_add_signed(ahead)
    }

    fn apply(&mut self, layout: Layout, placement: Placement, report: Option<CommitSync>) -> Step {
        self.applied = Some((layout.clone(), placement));
        self.placed = true;
        Step {
            hide_all: false,
            place: Some((layout, placement)),
            report,
        }
    }
}

#[cfg(test)]
mod tests;
