//! Supply screen facts and borrow VT for one pass. A read is registered
//! only after the pass has returned an owned need and progress.

use std::collections::VecDeque;

use keepdeck_vt::{RenderView, VtEmulator};

use super::{Feeder, Step};
use crate::domain::frame::area::Area;
use crate::domain::frame::shown::{Painted, Shown, Whole};
use crate::domain::frame::{self, Overlay, Prepared};
use crate::domain::jumps::Refusal;
use crate::domain::search::{live_text, Hit, Tints};
use crate::domain::theme::TerminalTheme;
use crate::domain::views::jump::Answer;
use crate::domain::views::published::{Origin, Published};
use crate::domain::views::seating::{Miss, Outcome, Screen, Seat};
use crate::domain::views::tinting::Laid;
use crate::domain::views::{self, Draw, Seated, Views};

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

/// A frame painted but for its search's tints, with the hits to tint: all of
/// them, and those of its history rows as the next frame may take them.
pub(super) struct Made {
    pub prepared: Prepared,
    pub origin: Origin,
    pub hits: Vec<Hit>,
    pub tints: Option<Tints>,
}

/// Paint what `take` reads of `screen` for `draw`, seated at `seat`, with
/// the rows `published` has — its rows and what the rectangle over them
/// covers. The rows are painted before VT is told to keep them: what it keeps
/// is what was read, not a range counted again. The history's rows on screen
/// already are not read again, and the whole history is never counted.
fn paint(
    screen: &mut VtEmulator,
    theme: &TerminalTheme,
    draw: &Draw,
    seat: Seat,
    published: Option<&Published>,
    take: impl for<'a> FnOnce(
        &RenderView<'a>,
        &Painted<'a>,
    ) -> Result<(Whole<'a>, Option<Area>), Miss>,
) -> Result<(Prepared, Origin), Miss> {
    let overlay = Overlay {
        found: None,
        highlights: &draw.highlights,
        cursor: draw.cursor,
        preedit: draw.preedit.as_deref(),
        bar: draw.bar,
    };
    let painted = published.map_or_else(Painted::default, Published::painted);
    let (prepared, origin) = {
        // A live screen at its own width already has the total height.
        // Only a frame reaching into history or reflowing it needs sums.
        let width = usize::from(draw.cols);
        let live = screen.view();
        let view = if seat.seated.viewport == frame::Viewport::Bottom
            && width == live.cols()
            && usize::from(draw.rows) <= live.visible_rows()
        {
            live
        } else {
            screen.view_for_scrollbar(width)
        };
        let (whole, area) = take(&view, &painted)?;
        let origin = Origin {
            seat,
            measured: whole.measured,
            history: whole.history,
            text: whole.text(),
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
        (prepared, origin)
    };
    screen.show_prepared(draw.view.0, prepared.ids())?;
    Ok((prepared, origin))
}

/// The hits of `draw`'s search on the frame painted: on the history's rows
/// those `views` know, on the live screen's lines those they have now, which
/// are always in memory.
fn search(
    screen: &mut VtEmulator,
    views: &Views,
    draw: &Draw,
    (prepared, origin): (Prepared, Origin),
) -> Made {
    let tints = origin
        .text
        .as_ref()
        .and_then(|text| views.tints_on(screen, draw, text, &origin.seat.stamp));
    let mut hits = tints.as_ref().map_or_else(Vec::new, |tints| tints.hits().to_vec());
    let live = screen.view().live();
    let text = prepared.text().and_then(|text| live_text(text, live));
    if let (Some(needle), Some(text)) = (draw.needle(), text) {
        let _ = needle.hits(screen, text.start.line, &text, &mut hits);
    }
    Made {
        prepared,
        origin,
        hits,
        tints,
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
                Miss::Corner(corner) => Some((corner.need, Some(Laid::Corner(corner.point)))),
                Miss::Tints(need) => draw
                    .needle()
                    .map(|needle| (need, Some(Laid::Tints(needle.clone())))),
                Miss::Untinted | Miss::Stale | Miss::Lost => None,
            };
            if let Some((need, laid)) = missing {
                self.request_frame_read(draw.view, draw.attempt, need, None, laid, queue);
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
        let held = self.views.hold(&view, draw, seat, screen.wipes(), &painted);
        if !matches!(held, Err(Miss::Stale | Miss::Lost)) {
            self.tint(draw, seat)?;
        }
        held
    }

    /// Find the hits of `draw`'s search on the history's rows just read, while
    /// their records are in memory: one missing for that is asked for before
    /// the next one of the rows.
    fn tint(&mut self, draw: &Draw, seat: &Seat) -> Result<(), Miss> {
        let Some(screen) = &mut self.screen else {
            return Err(Miss::Stale);
        };
        let colors = screen.view().colors();
        let published = self.views.published(draw.view, &seat.stamp, colors);
        let painted = published
            .as_deref()
            .map_or_else(Painted::default, Published::painted);
        self.views.tint(screen, draw, seat, &painted)
    }

    /// Paint the frame seated at `seat`, its search's hits found first.
    fn prepare_frame(&mut self, draw: &Draw, seat: &Seat) -> Result<Made, Miss> {
        let miss = match self.paint_frame(draw, seat) {
            Err(miss) => miss,
            made => return made,
        };
        if matches!(miss, Miss::Stale | Miss::Lost) {
            return Err(miss);
        }
        self.tint(draw, seat)?;
        match miss {
            Miss::Untinted => self.paint_frame(draw, seat),
            miss => Err(miss),
        }
    }

    fn paint_frame(&mut self, draw: &Draw, seat: &Seat) -> Result<Made, Miss> {
        let Some(screen) = &mut self.screen else {
            return Err(Miss::Stale);
        };
        self.views.observe(facts(screen));
        let wipes = screen.wipes();
        let colors = screen.view().colors();
        let published = self.views.published(draw.view, &seat.stamp, colors);
        let views = &mut self.views;
        let painted = paint(
            screen,
            &self.theme,
            draw,
            *seat,
            published.as_deref(),
            |view, painted| views.gather(view, draw, seat, wipes, painted),
        )?;
        Ok(search(screen, &self.views, draw, painted))
    }

    /// The frame on screen in `draw`'s view painted again: the range it was
    /// measured at, its live rows as they are now. A miss when that range
    /// cannot be told by the screen any more, or it or the rectangle over it
    /// misses a record, which is not asked for; nor is one its search's hits
    /// miss, which are tinted as far as they are known.
    pub(super) fn refreshed_frame(&mut self, draw: &Draw) -> Result<Made, Miss> {
        let screen = self.screen.as_mut().ok_or(Miss::Stale)?;
        self.views.observe(facts(screen));
        let view = screen.view_for_step(usize::from(draw.cols));
        let stamp = self.views.stamp(&view, screen.wipes());
        let published = self
            .views
            .published(draw.view, &stamp, view.colors())
            .ok_or(Miss::Stale)?;
        let Origin { seat, measured, .. } = *published.origin();
        let views = &mut self.views;
        let painted = paint(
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
        )?;
        Ok(search(screen, &self.views, draw, painted))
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
            // Before anything else queued, so no other draw looks for the
            // same row again. No reading failed: the row is not there.
            Outcome::Refused(wanted) => {
                let answer = Answer::Refused(Refusal::Untold);
                queue.push_front(Step::Views(views::Event::Jumped { wanted, answer }));
                return None;
            }
        };
        Some(Seat { seated, stamp })
    }
}
