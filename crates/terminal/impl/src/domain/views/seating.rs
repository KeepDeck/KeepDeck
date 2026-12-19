//! Facts used by the views while placing a frame. The row's attempt
//! identifies the target and its FrameRead owns the only read binding.

use std::sync::Arc;

use keepdeck_vt::{LineNo, Need, RenderView, ShowError};

use super::relative::{self, Outcome, Progress, Tail};
use super::{Attempt, Draw, Effect, FrameRead, Position, Resume, Row, Seated, ViewId, Views};
use crate::domain::frame::shown::{self, Read, Shown, Whole};
use crate::domain::frame::Viewport;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Screen {
    pub alt: bool,
    pub wipes: u64,
    pub pending: bool,
    pub cols: usize,
    pub rows: usize,
}

/// A pending frame can open and close between two attempts. Remember
/// transitions once for the terminal, without visiting every view.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Geometry {
    screen: Option<Screen>,
    revision: u64,
    buffer: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Anchor {
    buffer: u64,
    tail: Tail,
}

#[derive(Debug, PartialEq)]
pub(super) struct Walk {
    revision: u64,
    progress: Progress,
}

#[derive(Debug, PartialEq)]
pub(super) struct Ready {
    stamp: Stamp,
    publish: bool,
    seated: Seated,
}

/// The screen a position was found on, at the width it was read at. A
/// position stands only while the screen still has the same stamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stamp {
    revision: u64,
    width: usize,
    first: LineNo,
    last: Option<Tail>,
}

/// Where a frame is to stand, and the screen that was decided on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Seat {
    pub seated: Seated,
    pub stamp: Stamp,
}

/// A frame begun for `seat` that misses a record. The rows read so far are
/// shared, as the views' state is cloned at every step.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Gathering {
    seat: Seat,
    at: Arc<Suspended>,
}

impl Gathering {
    /// Whether a later pass can go on with it on a screen stamped `now`.
    /// Output below a pinned range and eviction above it leave its rows as
    /// they were; one measured from the newest rows moves with them.
    fn lasts(&self, now: &Stamp) -> bool {
        let then = &self.seat.stamp;
        if then == now {
            return true;
        }
        let oldest = match &*self.at {
            Suspended::Range(progress) => progress.pinned_from(),
            Suspended::Rows(range) => range.pinned_from(),
        };
        then.revision == now.revision
            && then.width == now.width
            && oldest.is_some_and(|line| now.first <= line)
    }
}

/// Where its reading stopped. Nothing here borrows the screen.
#[derive(Clone, Debug, PartialEq)]
enum Suspended {
    /// Measuring the range.
    Range(shown::Progress),
    /// Reading the measured range, with its first rows already there.
    Rows(Shown),
}

/// Why a seated view has no whole frame to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// The target or the screen it was seated on has moved on.
    Stale,
    /// This record of the range is not in memory. The rows read so far wait
    /// for it with the target.
    Need(Need),
    /// Rows of the range are gone, or no longer follow one another.
    Lost,
}

impl From<ShowError> for Miss {
    fn from(error: ShowError) -> Self {
        match error {
            ShowError::Empty | ShowError::Lost | ShowError::Discontinuous => Self::Lost,
        }
    }
}

impl Geometry {
    pub(super) fn walk(&self, progress: Progress) -> Walk {
        Walk {
            revision: self.revision,
            progress,
        }
    }

    pub(super) fn resume(&self, walk: &Walk) -> Option<Progress> {
        (self.revision == walk.revision).then_some(walk.progress)
    }
}

impl Views {
    /// Keep the input anchor across turns of one unseated scroll. A reversal
    /// still starts a fresh walk even when the accumulated debt has not yet
    /// changed direction. The caller has already ruled out changed metrics.
    pub(super) fn continue_wheel(
        &self,
        view: ViewId,
        old: &Row,
        row: &mut Row,
        up: bool,
    ) -> Option<Effect> {
        let previous = old.wheel_up?;
        if !row.same_origin(old)
            || row.jump.is_some()
            || row.reveal.is_some()
            || !old.owed.is_finite()
            || !row.owed.is_finite()
            || old.owed == 0.0
            || row.owed == 0.0
            || old.owed.is_sign_negative() != row.owed.is_sign_negative()
        {
            return None;
        }
        if row.position == Position::Follow {
            let anchor = old.tail?;
            if anchor.buffer != self.geometry.buffer
                || anchor.tail.wipes != self.geometry.screen?.wipes
            {
                return None;
            }
            row.tail = Some(anchor);
        }
        if up != previous {
            return None;
        }
        let (walk, need) = match &old.read {
            FrameRead::Waiting { walk, need, .. } => (walk, Some(*need)),
            FrameRead::Continuing(walk) => (walk, None),
            _ => return None,
        };
        let progress = self.geometry.resume(walk)?.retarget(
            &self.seat_draw(view, row),
            row.tail.map(|anchor| anchor.tail),
        )?;
        row.read = FrameRead::Continuing(Arc::new(self.geometry.walk(progress)));
        // A normal Draw can check the cursor immediately and register the
        // record it actually needs before cancellation. While held only
        // an unchanged outstanding cursor can be rebound without a draw.
        if !self.held || !progress.awaits_record() {
            return None;
        }
        Some(Effect::ContinueRead {
            view,
            attempt: row.attempt,
            need: need?,
            progress,
        })
    }

    /// Record a VT observation in place. These facts affect neither timers
    /// nor other view effects and never require cloning the views.
    pub(crate) fn observe(&mut self, screen: Screen) {
        let geometry = &mut self.geometry;
        if geometry.screen != Some(screen) {
            if geometry.screen.is_some_and(|old| old.alt != screen.alt) {
                geometry.buffer += 1;
            }
            geometry.revision += 1;
            geometry.screen = Some(screen);
        }
    }

    pub(crate) fn anchored(&mut self, view: ViewId, attempt: Attempt, tail: Option<Tail>) {
        if let Some(row) = self.rows.get_mut(&view).filter(|row| row.attempt == attempt) {
            row.tail = tail.map(|tail| Anchor {
                buffer: self.geometry.buffer,
                tail,
            });
        }
    }

    fn tail(&self, draw: &Draw) -> Option<Tail> {
        let row = self.rows.get(&draw.view)?;
        let anchor = row.tail?;
        (row.attempt == draw.attempt && anchor.buffer == self.geometry.buffer)
            .then_some(anchor.tail)
    }

    /// Pointer queries can use the input anchor but never spend a walk.
    pub(crate) fn stood(&self, screen: &RenderView<'_>, draw: &Draw, wipes: u64) -> Outcome {
        relative::seat(screen, draw, wipes, self.tail(draw), None)
    }

    /// Only a Draw can use a prepared position. A successful Seated
    /// consumes it along with the movement owed by this attempt. A frame
    /// already begun keeps its seat, taken over to the screen of `stamp`:
    /// seating it anew could ask again for records it no longer needs.
    pub(crate) fn seat_frame(
        &mut self,
        screen: &RenderView<'_>,
        draw: &Draw,
        stamp: Stamp,
        wipes: u64,
    ) -> Option<Outcome> {
        let row = self.rows.get_mut(&draw.view)?;
        if row.attempt != draw.attempt || row.read.waiting().is_some() {
            return None;
        }
        row.gathering = row.gathering.take().filter(|begun| begun.lasts(&stamp));
        if let Some(begun) = &mut row.gathering {
            begun.seat.stamp = stamp;
            return Some(Outcome::Ready(begun.seat.seated));
        }
        let row = self.rows.get(&draw.view)?;
        if let FrameRead::Loaded { ready: Some(ready), .. } = &row.read {
            if ready.stamp == stamp {
                return (ready.publish || !self.held).then_some(Outcome::Ready(ready.seated));
            }
        }
        let progress = match &row.read {
            FrameRead::Continuing(walk) => self.geometry.resume(walk),
            _ => None,
        };
        Some(relative::seat(screen, draw, wipes, self.tail(draw), progress))
    }

    /// Finish the accepted read synchronously. A held update can consume
    /// the record now, but this pass never publishes or spends movement.
    pub(crate) fn resume_frame(
        &mut self,
        screen: &RenderView<'_>,
        resume: Resume,
        wipes: u64,
    ) -> Option<(Need, Progress)> {
        let row = self.rows.get(&resume.view)?;
        if row.attempt != resume.attempt
            || !matches!(row.read, FrameRead::Loaded { request, ready: None } if request == resume.request)
        {
            return None;
        }
        let draw = self.seat_draw(resume.view, row);
        let progress = resume.progress.filter(|_| screen.width() == usize::from(draw.cols).max(1));
        match relative::seat(screen, &draw, wipes, self.tail(&draw), progress) {
            Outcome::Need { need, progress } => Some((need, progress)),
            Outcome::Absolute => None,
            Outcome::Ready(seated) => {
                let stamp = self.stamp(screen, wipes);
                let row = self.rows.get_mut(&resume.view)?;
                row.read = FrameRead::Loaded {
                    request: resume.request,
                    ready: Some(Arc::new(Ready {
                        stamp,
                        publish: resume.publish,
                        seated,
                    })),
                };
                None
            }
        }
    }

    pub(crate) fn stamp(&self, screen: &RenderView<'_>, wipes: u64) -> Stamp {
        Stamp {
            revision: self.geometry.revision,
            width: screen.width(),
            first: screen.first(),
            last: Tail::at(screen, wipes),
        }
    }

    /// The rows `seat` shows, once all of them are there and both its
    /// target and its screen are still the ones it was found for. A missing
    /// record suspends the reading with the target; the next call for the
    /// same seat goes on from there, without the rows already read.
    pub(crate) fn gather<'a>(
        &mut self,
        screen: &RenderView<'a>,
        draw: &Draw,
        seat: &Seat,
        wipes: u64,
    ) -> Result<Whole<'a>, Miss> {
        let stamp = self.stamp(screen, wipes);
        let row = self
            .rows
            .get_mut(&draw.view)
            .filter(|row| row.attempt == seat.seated.attempt && row.read.waiting().is_none())
            .ok_or(Miss::Stale)?;
        // Whatever this call comes to, what was suspended before is spent.
        let gathering = row.gathering.take();
        if screen.width() != usize::from(draw.cols).max(1) || seat.stamp != stamp {
            return Err(Miss::Stale);
        }
        let rows = usize::from(draw.rows);
        // Seating has settled whether the frame begun still holds. Within
        // a pass it must be for this very seat, on this very screen.
        let mut outcome = match gathering.filter(|gathering| gathering.seat == *seat) {
            Some(gathering) => match Arc::unwrap_or_clone(gathering.at) {
                Suspended::Range(progress) => progress.resume(screen),
                Suspended::Rows(range) => shown::Outcome::Ready(range),
            },
            None => shown::start(screen, seat.seated.viewport, rows),
        };
        let (need, at) = loop {
            let range = match outcome {
                shown::Outcome::Ready(range) => range,
                shown::Outcome::Need { need, progress } => {
                    break (need, Suspended::Range(progress));
                }
                shown::Outcome::Lost => return Err(Miss::Lost),
            };
            match range.read(screen) {
                Read::Whole(whole) => return Ok(whole),
                Read::Need { need, range } => break (need, Suspended::Rows(range)),
                // It shows the newest rows, pressed to the bottom, where
                // no range is short.
                Read::Short => outcome = shown::start(screen, Viewport::Bottom, rows),
                Read::Lost => return Err(Miss::Lost),
            }
        };
        row.gathering = Some(Gathering {
            seat: *seat,
            at: Arc::new(at),
        });
        Err(Miss::Need(need))
    }

    /// Whether to seat a missed frame again, from its anchor. Only lost
    /// rows are worth it, and only once for a target. Otherwise the frame
    /// on screen stays.
    pub(crate) fn reseat(&mut self, view: ViewId, attempt: Attempt, miss: Miss) -> bool {
        if miss != Miss::Lost {
            return false;
        }
        let Some(row) = self
            .rows
            .get_mut(&view)
            .filter(|row| row.attempt == attempt && !row.reseated)
        else {
            return false;
        };
        row.reseated = true;
        match &mut row.read {
            FrameRead::Continuing(_) => row.read = FrameRead::Idle,
            FrameRead::Loaded { ready, .. } => *ready = None,
            FrameRead::Idle | FrameRead::Waiting { .. } | FrameRead::Failed(_) => {}
        }
        true
    }
}
