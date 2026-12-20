//! How long a view has gone without the frame it is to show: one wait a
//! view, from the first thing missing for a frame to that frame.
//!
//! - **What is waited for** is a record the frame misses, a rectangle's
//!   corner among them, or the exact height a dragged thumb is placed by
//!   ([`Views::awaits`]). It follows from the view's own state: what is read
//!   for a search, a link, the text of a selection or ahead of the view is
//!   no wait of its frame.
//! - **One wait, whatever it takes.** Record after record, and new targets
//!   before any frame is shown, go on with it: it has a mark of its own,
//!   neither a request's nor an attempt's.
//! - **It ends** with the frame ([`Event::Seated`](super::Event::Seated)), or
//!   once none is to come: the read or the height is refused or given up with
//!   no draw after it, the draw shows nothing
//!   ([`Event::Undrawn`](super::Event::Undrawn)), or the view is hidden. An
//!   update held open ends none but for a read refused: the screen's change
//!   at its close draws every view shown.
//! - **Another buffer** ends it too. A view still without its frame then
//!   waits anew.

use super::{Effect, FrameRead, ViewId, Views};

/// The mark of one wait, never given twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Wait(u64);

impl Views {
    /// Whether `view`, shown, lacks what its next frame takes: a record
    /// asked for, or the place its thumb was dragged to.
    pub(super) fn awaits(&self, view: ViewId) -> bool {
        let reads = || {
            self.rows
                .get(&view)
                .is_some_and(|row| row.read.waiting().is_some())
        };
        self.shown(view) && (reads() || (self.wanted(view).is_some() && !self.placed(view)))
    }

    /// Whether a wait of `view` goes on though it lacks nothing now: only a
    /// draw can tell then whether it is over.
    pub(super) fn awaits_draw(&self, view: ViewId) -> bool {
        self.rows.get(&view).is_some_and(|row| row.awaited.is_some()) && !self.awaits(view)
    }

    /// Begins and ends the waits of the views as they came here from
    /// `before`, about to carry out `effects`. The draw of `answered` is
    /// over, with its frame shown or with none.
    pub(super) fn settle_waits(
        &mut self,
        before: &Views,
        answered: Option<ViewId>,
        effects: &[Effect],
    ) {
        // What changes meanwhile is drawn by the screen's change.
        let closes = self.held || self.changing;
        let views: Vec<ViewId> = self.rows.keys().copied().collect();
        for view in views {
            let awaits = self.awaits(view);
            let shown = self.shown(view);
            let Some(row) = self.rows.get_mut(&view) else {
                continue;
            };
            if awaits {
                if row.awaited.is_none() {
                    row.awaited = Some(Wait(self.waits));
                    self.waits += 1;
                }
                continue;
            }
            let given_up = || !closes && before.awaits(view) && !draws(effects, view);
            if !shown
                || answered == Some(view)
                || matches!(row.read, FrameRead::Failed(_))
                || given_up()
            {
                row.awaited = None;
            }
        }
    }
}

/// Whether `effects` draw `view` whole, which its [`Effect::Refresh`] does
/// not.
fn draws(effects: &[Effect], view: ViewId) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Draw(draw) if draw.view == view))
}
