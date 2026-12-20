//! How long a view has gone without the frame it is to show: one wait a
//! view, from the first thing missing for a frame to that frame.
//!
//! - **What is waited for** is a record the frame misses, one for a
//!   rectangle's corner or its search's hits among them, or the exact height a dragged thumb is placed by
//!   ([`Views::awaits`]). It follows from the view's own state: what is read
//!   for a search's count or its pages, a link, the text of a selection or ahead of the view is
//!   no wait of its frame.
//! - **One wait, whatever it takes.** Record after record, and new targets
//!   before any frame is shown, go on with it: it has a mark of its own,
//!   neither a request's nor an attempt's.
//! - **It ends** with the frame ([`Event::Seated`](super::Event::Seated)), or
//!   once none is to come: the read or the height is refused or given up with
//!   no draw after it, the draw shows nothing
//!   ([`Event::Undrawn`](super::Event::Undrawn)), the view is hidden, or the
//!   screen fell: nothing is waited for on a fallen one. An update held
//!   open ends none but for a read refused: the screen's change at its close
//!   draws every view shown.
//! - **Another buffer** ends it too. A view still without its frame then
//!   waits anew.
//! - **Told once it is long.** A wait that lasts [`LATE`] makes its view
//!   late, and its end makes it late no more; each is told as it changes
//!   ([`Effect::Late`]), and a shorter wait tells nothing. One timer a wait
//!   names it by its mark, so a late one says nothing of the next.

use std::time::Duration;

use keepdeck_fsm::{stay, to, Next};

use super::{Effect, Event, FrameRead, Row, ViewId, Views};

/// How long a view waits for its frame before it is told late.
pub const LATE: Duration = Duration::from_millis(300);

/// The mark of one wait, never given twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wait(u64);

/// A view's wait as it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Awaited {
    wait: Wait,
    /// It lasted [`LATE`], and the view is told late.
    late: bool,
}

impl Row {
    fn late(&self) -> bool {
        self.awaited.is_some_and(|awaited| awaited.late)
    }

    /// What `view` is told as it goes with its row: that it is late no more.
    pub(super) fn late_over(&self, view: ViewId) -> Option<Effect> {
        self.late().then_some(Effect::Late { view, late: false })
    }

    /// The timer its wait needs, until it is told late.
    pub(super) fn turns_late(&self, view: ViewId) -> Option<Event> {
        let awaited = self.awaited.filter(|awaited| !awaited.late)?;
        Some(Event::Late {
            view,
            wait: awaited.wait,
        })
    }
}

impl Views {
    /// Whether `view`, shown, lacks what its next frame takes: a record
    /// asked for, or the place its thumb was dragged to.
    pub(super) fn awaits(&self, view: ViewId) -> bool {
        let reads = || {
            self.rows
                .get(&view)
                .is_some_and(|row| row.read.waiting().is_some())
        };
        !self.fallen
            && self.shown(view)
            && (reads() || (self.wanted(view).is_some() && !self.placed(view)))
    }

    /// Whether a wait of `view` goes on though it lacks nothing now: only a
    /// draw can tell then whether it is over.
    pub(super) fn awaits_draw(&self, view: ViewId) -> bool {
        self.rows.get(&view).is_some_and(|row| row.awaited.is_some()) && !self.awaits(view)
    }

    /// Begins and ends the waits of the views as they came here from
    /// `before`, about to carry out `effects`. The draw of `answered` is
    /// over, with its frame shown or with none. Gives what changed of which
    /// views are late.
    pub(super) fn settle_waits(
        &mut self,
        before: &Views,
        answered: Option<ViewId>,
        effects: &[Effect],
    ) -> Vec<Effect> {
        // What changes meanwhile is drawn by the screen's change.
        let closes = self.held || self.changing;
        let mut told = Vec::new();
        let views: Vec<ViewId> = self.rows.keys().copied().collect();
        for view in views {
            let awaits = self.awaits(view);
            let over = self.fallen || !self.shown(view) || answered == Some(view);
            let Some(row) = self.rows.get_mut(&view) else {
                continue;
            };
            let given_up = || !closes && before.awaits(view) && !draws(effects, view);
            if awaits {
                if row.awaited.is_none() {
                    row.awaited = Some(Awaited {
                        wait: Wait(self.waits),
                        late: false,
                    });
                    self.waits += 1;
                }
            } else if over || matches!(row.read, FrameRead::Failed(_)) || given_up() {
                row.awaited = None;
            }
            let late = row.late();
            if before.rows.get(&view).is_some_and(Row::late) != late {
                told.push(Effect::Late { view, late });
            }
        }
        told
    }
}

/// The timer of `view`'s `wait` fired: the view is late, if it is that wait
/// it still waits.
pub(super) fn lasted(state: &Views, view: ViewId, wait: Wait) -> Next<Views, Effect> {
    let mut next = state.clone();
    let awaited = next.rows.get_mut(&view).and_then(|row| row.awaited.as_mut());
    let Some(awaited) = awaited.filter(|awaited| awaited.wait == wait && !awaited.late) else {
        return stay();
    };
    awaited.late = true;
    to(next)
}

/// Whether `effects` draw `view` whole, which its [`Effect::Refresh`] does
/// not.
fn draws(effects: &[Effect], view: ViewId) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Draw(draw) if draw.view == view))
}
