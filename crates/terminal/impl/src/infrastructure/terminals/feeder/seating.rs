//! Supply screen facts and borrow VT for one pass. A read is registered
//! only after the pass has returned an owned need and progress.

use std::collections::VecDeque;

use keepdeck_vt::VtEmulator;

use super::{Feeder, Step};
use crate::domain::frame::{self, Overlay, Prepared};
use crate::domain::views::published::Origin;
use crate::domain::views::relative::Outcome;
use crate::domain::views::seating::{Miss, Screen, Seat};
use crate::domain::views::{self, Draw, Seated};

pub(super) fn facts(screen: &VtEmulator) -> Screen {
    let view = screen.view();
    Screen {
        alt: screen.modes().alt_screen,
        wipes: screen.wipes(),
        pending: screen.has_pending_frame(),
        cols: view.cols(),
        rows: view.visible_rows(),
    }
}

impl Feeder {
    /// Seat `draw`'s view and paint the frame it shows there, its rows kept
    /// by the history. With none, the frame on screen stays, and so do the
    /// rows kept for it.
    pub(super) fn whole_frame(
        &mut self,
        draw: &Draw,
        queue: &mut VecDeque<Step>,
    ) -> Option<(Seated, (Prepared, Origin))> {
        self.assemble(draw, queue, Self::prepare_frame)
    }

    /// Seat `draw`'s view and have the views keep the history's rows it
    /// shows there, with nothing painted.
    pub(super) fn hold_frame(&mut self, draw: &Draw, queue: &mut VecDeque<Step>) {
        self.assemble(draw, queue, Self::hold_history);
    }

    /// Seat the view, then `take` what it shows; a missing record of either
    /// is asked for, and the views say whether a miss is worth another try.
    fn assemble<T>(
        &mut self,
        draw: &Draw,
        queue: &mut VecDeque<Step>,
        take: fn(&mut Self, &Draw, &Seat) -> Result<T, Miss>,
    ) -> Option<(Seated, T)> {
        loop {
            let seat = self.seat_frame(draw, queue)?;
            let miss = match take(self, draw, &seat) {
                Ok(taken) => return Some((seat.seated, taken)),
                Err(miss) => miss,
            };
            if let Miss::Need(need) = miss {
                self.request_frame_read(draw.view, draw.attempt, need, None, queue);
            }
            if !self.views.reseat(draw.view, draw.attempt, miss) {
                return None;
            }
        }
    }

    fn hold_history(&mut self, draw: &Draw, seat: &Seat) -> Result<(), Miss> {
        let Some(screen) = &self.screen else {
            return Err(Miss::Stale);
        };
        self.views.observe(facts(screen));
        let view = screen.view_for_step(usize::from(draw.cols));
        self.views.hold(&view, draw, seat, screen.wipes())
    }

    /// The rows are painted before VT is told to keep them: what it keeps
    /// is what was read, not a range counted again.
    fn prepare_frame(&mut self, draw: &Draw, seat: &Seat) -> Result<(Prepared, Origin), Miss> {
        let Some(screen) = &mut self.screen else {
            return Err(Miss::Stale);
        };
        self.views.observe(facts(screen));
        let wipes = screen.wipes();
        let overlay = Overlay {
            found: None,
            highlights: &draw.highlights,
            cursor: draw.cursor,
            preedit: draw.preedit.as_deref(),
            bar: draw.bar,
        };
        let (prepared, origin) = {
            let view = screen.view_at(usize::from(draw.cols));
            let whole = self.views.gather(&view, draw, seat, wipes)?;
            let origin = Origin {
                seat: *seat,
                measured: whole.measured,
                history: whole.history,
                colors: view.colors().clone(),
            };
            let prepared = frame::prepare(
                &view,
                whole.placement,
                usize::from(draw.rows),
                &whole.rows,
                &self.theme,
                &overlay,
            );
            (prepared, origin)
        };
        screen.show_prepared(draw.view.0, prepared.ids())?;
        Ok((prepared, origin))
    }

    fn seat_frame(&mut self, draw: &Draw, queue: &mut VecDeque<Step>) -> Option<Seat> {
        let screen = self.screen.as_mut()?;
        self.views.observe(facts(screen));
        let cols = usize::from(draw.cols);
        let wipes = screen.wipes();
        let view = screen.view_for_step(cols);
        let stamp = self.views.stamp(&view, wipes);
        let seated = match self.views.seat_frame(&view, draw, stamp, wipes)? {
            Outcome::Absolute => views::seat(&screen.view_at(cols), draw, wipes),
            Outcome::Ready(seated) => seated,
            Outcome::Need { need, progress } => {
                self.request_frame_read(draw.view, draw.attempt, need, Some(progress), queue);
                return None;
            }
        };
        Some(Seat { seated, stamp })
    }
}
