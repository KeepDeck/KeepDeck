//! Facts used by the views while placing a frame. The row's attempt
//! identifies the target and its FrameRead owns the only read binding.

use std::sync::Arc;

use keepdeck_vt::{LineNo, Need, RenderView};

use super::relative::{self, Outcome, Progress, Tail};
use super::{Attempt, Draw, FrameRead, Resume, Seated, ViewId, Views};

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
        Some(self.stood(screen, draw, wipes))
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
