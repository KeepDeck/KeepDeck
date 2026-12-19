//! Facts used by the views while placing a frame. The row's attempt
//! identifies the target and its FrameRead owns the only read binding.

use std::sync::Arc;

use keepdeck_vt::{LineNo, Need, RenderView};

use super::relative::{self, Outcome, Progress, Tail};
use super::{Attempt, Draw, Effect, FrameRead, Position, Resume, Row, Seated, ViewId, Views};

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
    revision: u64,
    first: LineNo,
    last: Option<Tail>,
    publish: bool,
    seated: Seated,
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
    /// consumes it along with the movement owed by this attempt.
    pub(crate) fn seat_frame(
        &self,
        screen: &RenderView<'_>,
        draw: &Draw,
        wipes: u64,
    ) -> Option<Outcome> {
        let row = self.rows.get(&draw.view)?;
        if row.attempt != draw.attempt || row.read.waiting().is_some() {
            return None;
        }
        if let FrameRead::Loaded { ready: Some(ready), .. } = &row.read {
            if ready.revision == self.geometry.revision
                && ready.first == screen.first()
                && ready.last == Tail::at(screen, wipes)
            {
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
                let row = self.rows.get_mut(&resume.view)?;
                row.read = FrameRead::Loaded {
                    request: resume.request,
                    ready: Some(Arc::new(Ready {
                        revision: self.geometry.revision,
                        first: screen.first(),
                        last: Tail::at(screen, wipes),
                        publish: resume.publish,
                        seated,
                    })),
                };
                None
            }
        }
    }
}
