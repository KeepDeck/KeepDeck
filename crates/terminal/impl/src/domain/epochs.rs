//! When a layout of the page goes on the stage: in the Core Animation commit
//! that shows its epoch's marker, so a DOM hole and its pane move in one
//! frame.
//!
//! The page writes each layout's epoch into its marker in the same frame as
//! the DOM change, and sends the layout. Before each commit the display reads
//! the marker from WebKit's layer tree and tells this machine what the coming
//! commit shows. A page whose marker is never found is placed on arrival,
//! after a short wait, and the display says so; a marker that vanishes in a
//! commit is a page gone (its process crashed) or a tree WebKit rebuilt, and
//! every pane hides in that very commit. A new page connects before its first
//! commit, while WebKit still shows the page before; the panes of that page
//! stay under its holes until the commit that takes them away.
//!
//! The display runs the machine on the main thread and calls [`update`]
//! itself, inside the run loop's pass before each commit: a hop to a runtime
//! would miss the commit the pass rides. Its one timer, the wait for the
//! marker, comes back as [`Event::GiveUp`].

use std::collections::BTreeSet;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};

use super::layout::{Epoch, Layout, Slot};
use super::marker::MarkerFormat;
use super::place::Placement;

/// How long a layout waits for its marker before every layout is placed on
/// arrival.
pub const GIVE_UP: Duration = Duration::from_millis(100);

/// How the page's layouts are placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitSync {
    /// In the commit that shows their epoch's marker: a hole and its pane
    /// move in one frame.
    Exact,
    /// When they arrive: no marker was found in time. A pane may be a frame
    /// off its hole while it moves.
    OnArrival,
    /// The marker went from WebKit's tree (the page's process crashed, or
    /// WebKit rebuilt the tree): every pane hid in that commit. The layout
    /// placed last shows again if the marker comes back before the page
    /// connects anew.
    Lost,
}

/// How layouts are placed now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// No marker found yet in this page life (or it was lost): layouts wait.
    Waiting,
    /// In the commit that shows their marker.
    Exact,
    /// When they arrive: the marker was not found in time.
    OnArrival,
}

/// The epochs of one display: the page life's layouts, waiting or placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Epochs {
    format: MarkerFormat,
    /// Which page life this is: one more at each connect.
    life: u64,
    /// Ascending epochs, not placed yet.
    pending: Vec<Layout>,
    /// The last layout placed, and where.
    applied: Option<(Layout, Placement)>,
    /// The applied layout is on the stage; false after every pane was hidden
    /// for a lost marker, until it is placed again.
    on_stage: bool,
    /// The newest epoch the marker has shown.
    seen: Option<u64>,
    /// The marker was found in this page life.
    found: bool,
    mode: Mode,
    /// On arrival: look for the marker once after a layout arrived.
    recheck: bool,
    /// The page life before left panes on the stage, under its page, which
    /// WebKit shows until the new page's first commit.
    retiring: bool,
}

/// What the display tells the machine.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A page connected: a new page life, whose epochs start wherever the
    /// page starts them.
    Connect,
    /// A layout arrived; `placement` is where it would go now.
    Arrive {
        layout: Layout,
        placement: Placement,
    },
    /// A commit is about to happen: the epoch its marker shows (None: no
    /// marker of this page life in WebKit's tree), with the viewport at
    /// `placement`; `page_before`: the page life before's marker is still in
    /// the tree, so the page before still shows.
    Commit {
        marker: Option<u32>,
        placement: Placement,
        page_before: bool,
    },
    /// The wait for the marker is over.
    GiveUp(Wait),
    /// The painter was rebuilt after a lost device: every pane was made with
    /// the lost one.
    Rebuilt,
}

/// A wait for the marker: the one the page life's oldest waiting layout
/// started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wait {
    life: u64,
    oldest: Epoch,
}

/// What the display does to its stage, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Every pane goes.
    HideAll,
    /// This layout goes on the stage, placed so: each slot it shows shows
    /// there. A slot only a waiting layout shows keeps its pane, hidden and
    /// drawn as its Frame changes, for that layout's commit — the stage keeps
    /// exactly the [`listed`](Epochs::listed) slots, which hold this
    /// layout's — and every other pane goes.
    Place(Layout, Placement),
    /// How layouts are placed from now on.
    Report(CommitSync),
}

impl Epochs {
    /// The first page life, before its page connects.
    pub fn new(format: MarkerFormat) -> Epochs {
        Epochs {
            format,
            life: 0,
            pending: Vec::new(),
            applied: None,
            on_stage: false,
            seen: None,
            found: false,
            mode: Mode::Waiting,
            recheck: false,
            retiring: false,
        }
    }

    /// Nothing waits, nothing is placed, no lost layout waits for its marker
    /// and no page before is going: a commit has nothing to do.
    pub fn idle(&self) -> bool {
        self.pending.is_empty() && !self.on_stage && !self.lost() && !self.retiring
    }

    /// Whether a commit should look for the marker in all of WebKit's tree
    /// when the one it found last is gone: while layouts wait for it, while
    /// a layout is placed by it (to see it vanish), while a lost layout waits
    /// for it, and once after each arrival on arrival.
    pub fn wants_walk(&self) -> bool {
        match self.mode {
            Mode::Waiting => !self.pending.is_empty() || self.lost(),
            Mode::Exact => !self.pending.is_empty() || self.on_stage,
            Mode::OnArrival => self.recheck,
        }
    }

    /// The layout on the stage, and where it is placed.
    pub fn placed(&self) -> Option<&(Layout, Placement)> {
        self.applied.as_ref().filter(|_| self.on_stage)
    }

    /// The slots the layout on the stage and every waiting layout show: the
    /// panes the stage keeps.
    pub fn listed(&self) -> BTreeSet<Slot> {
        let placed = self.placed().map(|(layout, _)| layout);
        placed
            .into_iter()
            .chain(&self.pending)
            .flat_map(Layout::slots)
            .collect()
    }

    /// A layout placed in this page life was hidden for a lost marker.
    fn lost(&self) -> bool {
        self.found && !self.on_stage && self.applied.is_some()
    }

    /// The wait for the marker going on now: in a page life that has not
    /// found it, from its oldest waiting layout's arrival — or, while the
    /// page before still shows, from the commit that takes it away, since
    /// the new page's marker cannot show before.
    fn wait(&self) -> Option<Wait> {
        let oldest = self
            .pending
            .first()
            .filter(|_| self.mode == Mode::Waiting && !self.retiring)?;
        Some(Wait {
            life: self.life,
            oldest: oldest.epoch,
        })
    }

    /// A new page life: everything forgotten. Panes the page before left on
    /// the stage stay under its holes while it shows; with none, every pane
    /// (one only made for a waiting layout) goes now.
    fn connect(&mut self) -> Vec<Effect> {
        let retiring = self.on_stage || self.retiring;
        *self = Epochs {
            life: self.life + 1,
            retiring,
            ..Epochs::new(self.format)
        };
        if retiring {
            Vec::new()
        } else {
            vec![Effect::HideAll]
        }
    }

    /// `layout` arrived; `placement` is where it would go now.
    fn arrive(&mut self, layout: Layout, placement: Placement) -> Vec<Effect> {
        let epoch = layout.epoch.0;
        let newest = self.pending.last().map(|pending| pending.epoch.0);
        let placed = self.applied.as_ref().map(|(applied, _)| applied.epoch.0);
        if newest.max(placed).is_some_and(|known| epoch <= known) {
            // Older than what is placed or waiting: never shown.
            return Vec::new();
        }
        let committed = self.mode == Mode::Exact && self.seen.is_some_and(|seen| epoch <= seen);
        if self.mode == Mode::OnArrival || committed {
            // On arrival — or its commit already happened, so this turn is
            // the earliest it can show.
            self.recheck = self.mode == Mode::OnArrival;
            self.pending.clear();
            return self.apply(layout, placement, None);
        }
        self.pending.push(layout);
        Vec::new()
    }

    /// The commit about to happen shows the marker's `marker`, with the
    /// viewport at `placement`, and the page before if `page_before`.
    fn commit(
        &mut self,
        marker: Option<u32>,
        placement: Placement,
        page_before: bool,
    ) -> Vec<Effect> {
        self.recheck = false;
        // The page before goes in this commit, or this page shows its marker:
        // the panes it left go, unless a layout of this page takes them over
        // in the same commit.
        let retired = self.retiring && (!page_before || marker.is_some());
        if retired {
            self.retiring = false;
        }
        let mut effects = self.placed_at(marker, placement);
        if retired && !places(&effects) {
            effects.insert(0, Effect::HideAll);
        }
        effects
    }

    /// What the commit places, by the marker this page life shows.
    fn placed_at(&mut self, marker: Option<u32>, placement: Placement) -> Vec<Effect> {
        let mut effects = match (self.mode, marker) {
            (Mode::Exact, Some(k)) => self.reached(k, placement, None),
            (Mode::Exact, None) => {
                self.pending.clear();
                self.on_stage = false;
                self.mode = Mode::Waiting;
                return vec![Effect::HideAll, Effect::Report(CommitSync::Lost)];
            }
            (Mode::Waiting, Some(k)) => {
                self.mode = Mode::Exact;
                let refound = self.found && !self.on_stage;
                self.found = true;
                let effects = self.reached(k, placement, Some(CommitSync::Exact));
                match (refound, self.applied.clone()) {
                    (true, Some((applied, _))) if !places(&effects) => {
                        self.apply(applied, placement, Some(CommitSync::Exact))
                    }
                    _ => effects,
                }
            }
            (Mode::Waiting, None) => Vec::new(),
            (Mode::OnArrival, Some(k)) => {
                self.mode = Mode::Exact;
                self.found = true;
                self.reached(k, placement, Some(CommitSync::Exact))
            }
            (Mode::OnArrival, None) => match self.pending.pop() {
                // Given up on the marker since the last commit: the newest
                // waiting layout is placed now.
                Some(newest) => {
                    self.pending.clear();
                    self.apply(newest, placement, None)
                }
                None => Vec::new(),
            },
        };
        if !places(&effects) && self.on_stage {
            if let Some((applied, before)) = &self.applied {
                if *before != placement {
                    let layout = applied.clone();
                    effects.extend(self.apply(layout, placement, None));
                }
            }
        }
        effects
    }

    /// No marker came in time: from now on layouts are placed when they
    /// arrive, and the newest waiting one at the next commit.
    fn give_up(&mut self, wait: Wait) -> Vec<Effect> {
        if self.wait() != Some(wait) {
            // A wait that ended otherwise: the marker was found, or a new
            // page life began.
            return Vec::new();
        }
        self.mode = Mode::OnArrival;
        vec![Effect::Report(CommitSync::OnArrival)]
    }

    /// Every pane goes, made with a painter that is gone; the layout on the
    /// stage is placed again, each of its views made anew.
    fn rebuilt(&self) -> Vec<Effect> {
        let again = self
            .placed()
            .map(|(layout, placement)| Effect::Place(layout.clone(), *placement));
        std::iter::once(Effect::HideAll).chain(again).collect()
    }

    /// The marker shows `k`: the newest waiting layout it reached is placed,
    /// and every older one dropped.
    fn reached(&mut self, k: u32, placement: Placement, report: Option<CommitSync>) -> Vec<Effect> {
        let shown = self.anchor(k);
        self.seen = Some(self.seen.map_or(shown, |seen| seen.max(shown)));
        let reached = self
            .pending
            .iter()
            .rposition(|pending| pending.epoch.0 <= shown);
        let layout = reached.and_then(|at| self.pending.drain(..=at).next_back());
        match layout {
            Some(layout) => self.apply(layout, placement, report),
            None => report.map(Effect::Report).into_iter().collect(),
        }
    }

    /// The absolute epoch the marker's `k` stands for: the one nearest the
    /// newest known epoch, within half a period either way.
    fn anchor(&self, k: u32) -> u64 {
        let newest = self
            .pending
            .last()
            .map(|pending| pending.epoch.0)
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

    /// `layout` goes on the stage, placed so; then `report` is said.
    fn apply(
        &mut self,
        layout: Layout,
        placement: Placement,
        report: Option<CommitSync>,
    ) -> Vec<Effect> {
        self.applied = Some((layout.clone(), placement));
        self.on_stage = true;
        std::iter::once(Effect::Place(layout, placement))
            .chain(report.map(Effect::Report))
            .collect()
    }
}

/// Whether `effects` place a layout.
fn places(effects: &[Effect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Place(..)))
}

/// What `event` does to the epochs `state`, and to the stage.
pub fn update(state: &Epochs, event: Event) -> Next<Epochs, Effect> {
    let mut next = state.clone();
    let effects = match event {
        Event::Connect => next.connect(),
        Event::Arrive { layout, placement } => next.arrive(layout, placement),
        Event::Commit {
            marker,
            placement,
            page_before,
        } => next.commit(marker, placement, page_before),
        Event::GiveUp(wait) => next.give_up(wait),
        Event::Rebuilt => next.rebuilt(),
    };
    let moved = if next == *state { stay() } else { to(next) };
    effects.into_iter().fold(moved, Next::run)
}

/// What the epochs `state` needs while it lasts: while a page life's layouts
/// wait for their marker, the end of that wait.
pub fn work(state: &Epochs) -> Owed<Effect, Event> {
    match state.wait() {
        Some(wait) => Owed::nothing().after(GIVE_UP, Event::GiveUp(wait)),
        None => Owed::nothing(),
    }
}

#[cfg(test)]
mod tests;
