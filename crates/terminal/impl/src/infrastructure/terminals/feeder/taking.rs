//! The feeder's side of a press and of what it drags: the pointer told to the
//! views with the word or the line they take there, when it is at hand. One
//! that is not is kept here by the part of the selection it is for, until the
//! views say it goes on ([`crate::domain::views::taking`]).

use std::collections::VecDeque;

use super::{seating, Feeder, Shows, Step};
use crate::domain::display::Drawn;
use crate::domain::layout::ViewId;
use crate::domain::pointer::{Action, Hit, Place, Pointer, TextHit};
use crate::domain::under::{Taken, TextRead, Untold};
use crate::domain::views::{
    self,
    taking::{Ask, Came, Part},
};

/// What a reading with no answer waits for; none for one that is over.
fn waits(untold: Untold) -> Option<Came> {
    match untold {
        Untold::Need(need) => Some(Came::Missing(need.reserve)),
        Untold::Open => Some(Came::Open),
        Untold::Changed | Untold::Lost => None,
    }
}

impl Feeder {
    /// `pointer` over `view`, which presses, holds or lets go, told to the
    /// views: with where it is in the text of the frame `shows` gives and what
    /// they take there — nothing, when they do without it
    /// ([`views::reads_text`]) or no frame can tell: the pointer is heard all
    /// the same — whether the program hears the mouse and, for a press, what
    /// the view shows on screen: all a press does goes by that one frame.
    /// Nothing for a fallen screen.
    pub(super) fn touch(
        &mut self,
        view: ViewId,
        pointer: Pointer,
        shows: Shows,
        queue: &mut VecDeque<Step>,
    ) {
        let Some(tracking) = self.tracking() else {
            return;
        };
        let pressed = match pointer.action {
            Action::Down => shows(self, view),
            Action::Move | Action::Up => None,
        };
        let thumb = pressed.as_ref().is_some_and(Drawn::has_thumb);
        let seen = pressed.as_ref().and_then(|drawn| self.seen(view, drawn));
        let drawn = match pointer.action {
            _ if !views::reads_text(&self.views, view, pointer, tracking, thumb) => None,
            Action::Down => pressed,
            Action::Move | Action::Up => shows(self, view),
        };
        let place = drawn.and_then(|drawn| self.place(view, pointer, drawn));
        let mut text = place.as_ref().map(|(_, place)| TextHit::of(place));
        let mut waiting = None;
        if let (Some((drawn, place)), Some(text)) = (&place, &mut text) {
            if let Some(ask) = views::takes(&self.views, view, pointer, tracking, text) {
                let read = TextRead::of(ask.grain, drawn, place);
                waiting = self.begin(ask, read, text);
            }
        }
        let event = views::Event::Pointer {
            view,
            pointer,
            hit: Box::new(Hit { text, link: None }),
            tracking,
            thumb,
            seen,
        };
        self.step_views(event, queue);
        if let Some((ask, came, read)) = waiting {
            self.tell_taken(view, ask, came, read, queue);
        } else if place.is_some() && self.views.taking(view) {
            self.takings.remove(&(view, Part::End));
            self.step_views(views::Event::Settled { view }, queue);
        }
    }

    /// The reading kept for `ask` of `view`'s selection gone on with.
    pub(super) fn take(&mut self, view: ViewId, ask: Ask, queue: &mut VecDeque<Step>) {
        let Some(mut read) = self.takings.remove(&(view, ask.part)) else {
            return;
        };
        let came = match self.step_text(&mut read) {
            Ok(taken) => Came::Told(taken),
            Err(untold) => waits(untold).unwrap_or(Came::Untold),
        };
        self.tell_taken(view, ask, came, read, queue);
    }

    /// Where `pointer` is in the text `drawn` shows of `view`, with it.
    fn place(&mut self, view: ViewId, pointer: Pointer, drawn: Drawn) -> Option<(Drawn, Place)> {
        if !self.tells(view, &drawn) {
            return None;
        }
        let place = Place::of(&drawn, pointer.at)?;
        Some((drawn, place))
    }

    /// The first step of `read` for `ask`: its answer put in `text`, or the
    /// reading given back with what it waits for.
    fn begin(
        &mut self,
        ask: Ask,
        mut read: TextRead,
        text: &mut TextHit,
    ) -> Option<(Ask, Came, TextRead)> {
        if ask.behind {
            return Some((ask, Came::Behind, read));
        }
        match self.step_text(&mut read) {
            Ok(Taken::Word(word)) => text.word = word,
            Ok(Taken::Line(line)) => text.line = Some(line),
            Err(untold) => return waits(untold).map(|came| (ask, came, read)),
        }
        None
    }

    /// The next step of `read`, on the screen as it is now.
    fn step_text(&mut self, read: &mut TextRead) -> Result<Taken, Untold> {
        let Some(screen) = &mut self.screen else {
            return Err(Untold::Lost);
        };
        self.views.observe(seating::facts(screen));
        read.step(screen, self.views.moment())
    }

    /// What `read`, for `ask`, came to told to the views; it is kept while
    /// they wait for it, in place of the one before for the same part.
    fn tell_taken(
        &mut self,
        view: ViewId,
        ask: Ask,
        came: Came,
        read: TextRead,
        queue: &mut VecDeque<Step>,
    ) {
        self.step_views(views::Event::Took { view, ask, came }, queue);
        if self.views.waits(view, ask.part) {
            self.takings.insert((view, ask.part), read);
        }
    }
}
