//! Supply screen facts and borrow VT for one pass. A read is registered
//! only after the pass has returned an owned need and progress.

use std::collections::VecDeque;

use keepdeck_vt::{RenderView, VtEmulator};

use super::{Feeder, Step};
use crate::domain::frame::area::Area;
use crate::domain::frame::shown::{Painted, Shown, Whole};
use crate::domain::frame::{self, Overlay, Prepared};
use crate::domain::search::Hit;
use crate::domain::theme::TerminalTheme;
use crate::domain::views::published::{self, Origin, Published};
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

/// A frame painted but for its search's tints, with the hits to tint.
pub(super) struct Made {
    pub prepared: Prepared,
    pub origin: Origin,
    pub hits: Vec<Hit>,
}

/// Paint what `take` reads of `screen` for `draw`, seated at `seat`, with
/// the rows `published` has — its rows and what the rectangle over them
/// covers — and find its search's hits. The rows are painted before VT is
/// told to keep them: what it keeps is what was read, not a range counted
/// again. The history's rows on screen already are neither read nor searched
/// again, and the whole history is never counted.
fn make(
    screen: &mut VtEmulator,
    theme: &TerminalTheme,
    draw: &Draw,
    seat: Seat,
    published: Option<&Published>,
    take: impl for<'a> FnOnce(
        &RenderView<'a>,
        &Painted<'a>,
    ) -> Result<(Whole<'a>, Option<Area>), Miss>,
) -> Result<Made, Miss> {
    let overlay = Overlay {
        found: None,
        highlights: &draw.highlights,
        cursor: draw.cursor,
        preedit: draw.preedit.as_deref(),
        bar: draw.bar,
    };
    let painted = published.map_or_else(Painted::default, Published::painted);
    let (prepared, origin, fresh) = {
        let view = screen.view_for_step(usize::from(draw.cols));
        let (whole, area) = take(&view, &painted)?;
        let origin = Origin {
            seat,
            measured: whole.measured,
            history: whole.history,
            colors: view.colors().clone(),
        };
        let prepared = frame::prepare(
            &view,
            whole.placement,
            usize::from(draw.rows),
            &whole.rows,
            theme,
            &overlay,
            area,
        );
        (prepared, origin, whole.fresh())
    };
    screen.show_prepared(draw.view.0, prepared.ids())?;
    let hits = match (draw.found.as_deref(), prepared.text()) {
        (Some(found), Some(text)) => published::hits(screen, found, text, fresh, published),
        _ => Vec::new(),
    };
    Ok(Made {
        prepared,
        origin,
        hits,
    })
}

impl Feeder {
    /// Seat `draw`'s view and paint the frame it shows there, its rows kept
    /// by the history. With none, the frame on screen stays, and so do the
    /// rows kept for it.
    pub(super) fn whole_frame(
        &mut self,
        draw: &Draw,
        queue: &mut VecDeque<Step>,
    ) -> Option<(Seated, Made)> {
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
            let missing = match miss {
                Miss::Need(need) => Some((need, None)),
                Miss::Corner(corner) => Some((corner.need, Some(corner.point))),
                Miss::Stale | Miss::Lost => None,
            };
            if let Some((need, corner)) = missing {
                self.request_frame_read(draw.view, draw.attempt, need, None, corner, queue);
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
        let published = self.views.published(draw.view, &seat.stamp, view.colors());
        let painted = published
            .as_deref()
            .map_or_else(Painted::default, Published::painted);
        self.views.hold(&view, draw, seat, screen.wipes(), &painted)
    }

    fn prepare_frame(&mut self, draw: &Draw, seat: &Seat) -> Result<Made, Miss> {
        let Some(screen) = &mut self.screen else {
            return Err(Miss::Stale);
        };
        self.views.observe(facts(screen));
        let wipes = screen.wipes();
        let colors = screen.view().colors();
        let published = self.views.published(draw.view, &seat.stamp, colors);
        let views = &mut self.views;
        make(
            screen,
            &self.theme,
            draw,
            *seat,
            published.as_deref(),
            |view, painted| views.gather(view, draw, seat, wipes, painted),
        )
    }

    /// The frame on screen in `draw`'s view painted again: the range it was
    /// measured at, its live rows as they are now. None when that range
    /// cannot be told by the screen any more, or it or the rectangle over it
    /// misses a record, which is not asked for.
    pub(super) fn refreshed_frame(&mut self, draw: &Draw) -> Option<Made> {
        let screen = self.screen.as_mut()?;
        self.views.observe(facts(screen));
        let view = screen.view_for_step(usize::from(draw.cols));
        let stamp = self.views.stamp(&view, screen.wipes());
        let published = self.views.published(draw.view, &stamp, view.colors())?;
        let Origin { seat, measured, .. } = *published.origin();
        let views = &mut self.views;
        make(
            screen,
            &self.theme,
            draw,
            Seat { stamp, ..seat },
            Some(&*published),
            |view, painted| {
                let whole = Shown::of(measured).read(view, painted)?;
                let area = views.area(draw, view, &stamp, &whole.rows);
                Ok((whole, area.map_err(Miss::Corner)?))
            },
        )
        .ok()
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
                self.request_frame_read(draw.view, draw.attempt, need, Some(progress), None, queue);
                return None;
            }
        };
        Some(Seat { seated, stamp })
    }
}
