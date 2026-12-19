//! Supply screen facts and borrow VT for one pass. A read is registered
//! only after the pass has returned an owned need and progress.

use std::collections::VecDeque;

use keepdeck_vt::VtEmulator;

use super::{Feeder, Step};
use crate::domain::views::relative::Outcome;
use crate::domain::views::seating::Screen;
use crate::domain::views::{self, Draw, Resume, Seated};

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
    pub(super) fn resume_frame(&mut self, resume: Resume, queue: &mut VecDeque<Step>) {
        let Some(screen) = &self.screen else {
            return;
        };
        let view = screen.view_for_step(usize::from(resume.cols));
        if let Some((need, progress)) = self.views.resume_frame(&view, resume, screen.wipes()) {
            self.request_frame_read(resume.view, resume.attempt, need, progress, queue);
        }
    }

    pub(super) fn seat_frame(&mut self, draw: &Draw, queue: &mut VecDeque<Step>) -> Option<Seated> {
        let screen = self.screen.as_mut()?;
        self.views.observe(facts(screen));
        let cols = usize::from(draw.cols);
        let wipes = screen.wipes();
        let view = screen.view_for_step(cols);
        match self.views.seat_frame(&view, draw, wipes)? {
            Outcome::Absolute => Some(views::seat(&screen.view_at(cols), draw, wipes)),
            Outcome::Ready(seated) => Some(seated),
            Outcome::Need { need, progress } => {
                self.request_frame_read(draw.view, draw.attempt, need, progress, queue);
                None
            }
        }
    }
}
