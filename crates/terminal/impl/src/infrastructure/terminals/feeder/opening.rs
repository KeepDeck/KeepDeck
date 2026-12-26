//! The feeder's side of a click that asks for a link: read anew in the frame
//! that was on screen as it came, a step at a time, and what it came to told
//! to the views, which say what it waits for and what it is answered
//! ([`crate::domain::views::opening`]).

use std::collections::VecDeque;

use super::{seating, Feeder, Flow, Step};
use crate::domain::display::Drawn;
use crate::domain::gesture::CssPoint;
use crate::domain::layout::ViewId;
use crate::domain::links::Link;
use crate::domain::pointer::Place;
use crate::domain::under::{LinkRead, Untold};
use crate::domain::views::{
    self,
    opening::{Came, ClickId},
};

/// Who waits to hear the link a click opens: told once, and that there is
/// none when it is dropped before.
pub(in crate::infrastructure::terminals) struct LinkAnswer(
    Option<Box<dyn FnOnce(Option<Link>) + Send>>,
);

impl LinkAnswer {
    pub(in crate::infrastructure::terminals) fn new(
        done: impl FnOnce(Option<Link>) + Send + 'static,
    ) -> LinkAnswer {
        LinkAnswer(Some(Box::new(done)))
    }

    pub(in crate::infrastructure::terminals) fn tell(mut self, link: Option<Link>) {
        self.say(link);
    }

    fn say(&mut self, link: Option<Link>) {
        if let Some(done) = self.0.take() {
            done(link);
        }
    }
}

impl Drop for LinkAnswer {
    fn drop(&mut self) {
        self.say(None);
    }
}

/// A click not answered yet.
pub(super) struct Click {
    answer: LinkAnswer,
    /// Its reading, while it waits.
    read: Option<LinkRead>,
}

impl Feeder {
    /// A click at `point` of `view`, on the frame `drawn`, asks for the link it
    /// opens, to `answer`.
    pub(super) fn open(
        &mut self,
        view: ViewId,
        point: CssPoint,
        drawn: Option<Drawn>,
        answer: LinkAnswer,
    ) -> Flow {
        let click = ClickId(self.next_click);
        self.next_click += 1;
        self.clicks.insert(click, Click { answer, read: None });
        let mut queue = VecDeque::new();
        let shown = drawn.as_ref().and_then(|drawn| drawn.frame.link.clone());
        self.step_views(views::Event::Clicked { view, click, shown }, &mut queue);
        if self.views.opens(view, click) {
            match drawn.and_then(|drawn| self.near(view, point, &drawn)) {
                Some(read) => self.read_link(view, click, read, &mut queue),
                None => self.tell_link(view, click, Came::Untold, &mut queue),
            }
        }
        self.run_steps(queue)
    }

    /// The reading kept for `click` on `view` gone on with.
    pub(super) fn go_open(&mut self, view: ViewId, click: ClickId, queue: &mut VecDeque<Step>) {
        let kept = self.clicks.get_mut(&click);
        if let Some(read) = kept.and_then(|kept| kept.read.take()) {
            self.read_link(view, click, read, queue);
        }
    }

    /// The `link` `click` opens handed to who waits for it.
    pub(super) fn opened(&mut self, click: ClickId, link: Option<Link>) {
        if let Some(kept) = self.clicks.remove(&click) {
            kept.answer.tell(link);
        }
    }

    /// The reading of the link a click at `point` of `view` opens in `drawn`,
    /// which a later frame may have taken the place of; none over its
    /// scrollbar, when that frame cannot tell, or for a fallen screen.
    fn near(&mut self, view: ViewId, point: CssPoint, drawn: &Drawn) -> Option<LinkRead> {
        let tracking = self.tracking()?;
        if !views::over_text(&self.views, view, point, tracking, drawn.has_thumb()) {
            return None;
        }
        if !self.tells(view, drawn) {
            return None;
        }
        let place = Place::of(drawn, point)?;
        Some(LinkRead::near(drawn, &place, self.references))
    }

    /// The next step of `read`, for `click`, on the screen as it is now. It is
    /// kept while the click is not answered.
    fn read_link(
        &mut self,
        view: ViewId,
        click: ClickId,
        mut read: LinkRead,
        queue: &mut VecDeque<Step>,
    ) {
        let came = match &mut self.screen {
            Some(screen) => {
                self.views.observe(seating::facts(screen));
                match read.step(screen, self.views.moment()) {
                    Ok(told) => Came::Told(told),
                    Err(Untold::Need(need)) => Came::Missing(need.reserve),
                    Err(Untold::Open) => Came::Open,
                    Err(Untold::Changed | Untold::Lost) => Came::Untold,
                }
            }
            None => Came::Untold,
        };
        self.tell_link(view, click, came, queue);
        if let Some(kept) = self.clicks.get_mut(&click) {
            kept.read = Some(read);
        }
    }

    fn tell_link(
        &mut self,
        view: ViewId,
        click: ClickId,
        came: Came,
        queue: &mut VecDeque<Step>,
    ) {
        self.step_views(views::Event::LinkCame { view, click, came }, queue);
    }
}
