//! A view's suspended scroll owns only coordinates and a read binding.
//! Borrow VT for one pass, then register a miss after that borrow ends.

use std::collections::{BTreeMap, VecDeque};

use keepdeck_vt::{LineNo, Need, VtEmulator};

use super::{Feeder, Step};
use crate::domain::layout::ViewId;
use crate::domain::reads::RequestId;
use crate::domain::scroll::Segment;
use crate::domain::views::relative::{self, Outcome, Progress, Tail};
use crate::domain::views::{self, Attempt, Draw, Metrics, Position, Resume, Seated};

#[derive(Default)]
pub(super) struct Seats {
    by_view: BTreeMap<ViewId, Seat>,
}

struct Seat {
    attempt: Attempt,
    screen: Screen,
    tail: Option<Tail>,
    stage: Stage,
}

enum Stage {
    Start,
    Waiting {
        request: RequestId,
        need: Need,
        target: Target,
        progress: Option<Progress>,
    },
    Ready {
        target: Target,
        seated: Seated,
        publish: bool,
        first: LineNo,
        last: Option<Tail>,
    },
}

/// Cursor blinks and overlays do not change a walk. The draw supplying
/// the eventual frame always provides those afresh.
#[derive(PartialEq)]
struct Target {
    position: Position,
    by: f64,
    cols: u16,
    rows: u16,
    metrics: Option<Metrics>,
    glide: Option<Segment>,
}

impl From<&Draw> for Target {
    fn from(draw: &Draw) -> Self {
        Self {
            position: draw.position,
            by: draw.by,
            cols: draw.cols,
            rows: draw.rows,
            metrics: draw.metrics,
            glide: draw.glide,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Screen {
    alt: bool,
    wipes: u64,
    pending: bool,
    cols: usize,
    rows: usize,
}

impl From<&VtEmulator> for Screen {
    fn from(screen: &VtEmulator) -> Self {
        let view = screen.view();
        Self {
            alt: screen.modes().alt_screen,
            wipes: screen.wipes(),
            pending: screen.has_pending_frame(),
            cols: view.cols(),
            rows: view.visible_rows(),
        }
    }
}

impl Seat {
    fn observe(&mut self, now: Screen) {
        if self.screen == now {
            return;
        }
        if self.screen.alt != now.alt {
            self.tail = None;
        }
        self.screen = now;
        // Keep the address of an outstanding read even when its Seek
        // cannot be used. The accepted answer will start a fresh walk.
        match &mut self.stage {
            Stage::Waiting { progress, .. } => *progress = None,
            _ => self.stage = Stage::Start,
        }
    }

    fn accepts(&self, attempt: Attempt, request: RequestId, need: Need) -> bool {
        self.attempt == attempt
            && matches!(self.stage, Stage::Waiting { request: id, need: record, .. }
                if id == request && record == need)
    }
}

impl Seats {
    /// Observe intermediate transitions too, such as a pending frame that
    /// opens and closes entirely between request and answer.
    pub(super) fn observe(&mut self, screen: &VtEmulator) {
        if self.by_view.is_empty() {
            return;
        }
        let now = Screen::from(screen);
        for seat in self.by_view.values_mut() {
            seat.observe(now);
        }
    }

    pub(super) fn anchor(&mut self, screen: &VtEmulator, view: ViewId, attempt: Attempt) {
        self.by_view.insert(
            view,
            Seat {
                attempt,
                screen: Screen::from(screen),
                tail: Tail::at(&screen.view(), screen.wipes()),
                stage: Stage::Start,
            },
        );
    }

    pub(super) fn forget(&mut self, view: ViewId) {
        self.by_view.remove(&view);
    }

    pub(super) fn cancel(&mut self, view: ViewId, request: RequestId) {
        if self.by_view.get(&view).is_some_and(|seat| {
            matches!(seat.stage, Stage::Waiting { request: id, .. } if id == request)
        }) {
            self.forget(view);
        }
    }

    pub(super) fn failed(
        &mut self,
        view: ViewId,
        attempt: Attempt,
        request: RequestId,
        need: Need,
    ) {
        if self
            .by_view
            .get(&view)
            .is_some_and(|seat| seat.accepts(attempt, request, need))
        {
            self.forget(view);
        }
    }

    /// Pointer queries neither consume a continuation nor initiate a read.
    pub(super) fn stood(&self, screen: &mut VtEmulator, draw: &Draw) -> Option<Seated> {
        let tail = self
            .by_view
            .get(&draw.view)
            .filter(|seat| {
                seat.attempt == draw.attempt && seat.screen.alt == screen.modes().alt_screen
            })
            .and_then(|seat| seat.tail);
        let cols = usize::from(draw.cols);
        let wipes = screen.wipes();
        match relative::seat(&screen.view_for_step(cols), draw, wipes, tail, None) {
            Outcome::Need { .. } => None,
            Outcome::Ready(seated) => Some(seated),
            Outcome::Absolute => Some(views::seat(&screen.view_at(cols), draw, wipes)),
        }
    }
}

impl Feeder {
    pub(super) fn resume_frame(&mut self, resume: Resume, queue: &mut VecDeque<Step>) {
        let Some(draw) = self.views.resume_draw(resume) else {
            return;
        };
        if self.seats.by_view.get(&resume.view).is_some_and(|seat| {
            seat.accepts(resume.attempt, resume.request, resume.need)
        }) {
            let _ = self.seat_frame(&draw, Some(resume), queue);
        }
    }

    /// Only an ordinary Draw can proceed to the resident frame builder.
    /// A read response advances the walk even during a held update.
    pub(super) fn seat_frame(
        &mut self,
        draw: &Draw,
        resume: Option<Resume>,
        queue: &mut VecDeque<Step>,
    ) -> Option<Seated> {
        let screen = self.screen.as_mut()?;
        let now = Screen::from(&*screen);
        let mut seat = self
            .seats
            .by_view
            .remove(&draw.view)
            .filter(|seat| seat.attempt == draw.attempt)
            .unwrap_or(Seat {
                attempt: draw.attempt,
                screen: now,
                tail: None,
                stage: Stage::Start,
            });
        seat.observe(now);
        let target = Target::from(draw);
        let cols = usize::from(draw.cols);
        let progress = match &seat.stage {
            Stage::Waiting {
                target: old,
                progress,
                ..
            } if *old == target && resume.is_some_and(|read| read.cols == draw.cols) => *progress,
            Stage::Ready {
                target: old,
                seated,
                publish,
                first,
                last,
            } if *old == target
                && *first == screen.view().first()
                && *last == Tail::at(&screen.view(), now.wipes) =>
            {
                if !*publish && self.machine.holds() {
                    self.seats.by_view.insert(draw.view, seat);
                    return None;
                }
                return Some(*seated);
            }
            _ => None,
        };
        let outcome = relative::seat(
            &screen.view_for_step(cols),
            draw,
            now.wipes,
            seat.tail,
            progress,
        );
        seat.stage = match outcome {
            Outcome::Absolute => {
                return resume
                    .is_none()
                    .then(|| views::seat(&screen.view_at(cols), draw, now.wipes));
            }
            Outcome::Ready(seated) => {
                let Some(resume) = resume else {
                    return Some(seated);
                };
                Stage::Ready {
                    target,
                    seated,
                    publish: resume.publish,
                    first: screen.view().first(),
                    last: Tail::at(&screen.view(), now.wipes),
                }
            }
            Outcome::Need { need, progress } => {
                let request = self.request_frame_read(draw.view, draw.attempt, need, queue)?;
                Stage::Waiting {
                    request,
                    need,
                    target,
                    progress: Some(progress),
                }
            }
        };
        self.seats.by_view.insert(draw.view, seat);
        None
    }
}
