//! Where the terminals' views are shown: the display, once one is attached,
//! and which terminal each view shows — the routes' machine
//! ([`crate::domain::routes`]), stepped here. A feeder shows a Frame in a
//! view, or lets a view go, only while the view is routed to its terminal —
//! the route read and the display called under one lock, so no layout that
//! moves the view and no new page life comes between the two; the page's
//! layout is placed on the display under the same lock, as its routes are
//! stepped — and a view the page let go is forgotten there in the same
//! step — so place, connect, show, release and forget reach the display in
//! the order they were decided. A call that names a view reaches its terminal only if the
//! page has not let the view go, checked and sent under the same lock, and
//! a feeder tells the page of a view only while the view is routed to its
//! terminal, but for the end of what it told of the view's frame. It decides
//! nothing: which view shows which terminal, and which is gone, is the
//! routes'.

use std::sync::{Arc, Mutex};

use keepdeck_fsm::Next;
use keepdeck_lifecycle_api::SessionId;

use crate::domain::display::{Drawn, FrameSource, TerminalDisplay};
use crate::domain::frame::Frame;
use crate::domain::layout::{Layout, Listed, ViewId, ViewTerminal};
use crate::domain::routes::{self, Effect, Event, Laid, Routes};
use crate::infrastructure::render_loop::lock;

/// The routes and the display, under one lock.
#[derive(Default)]
pub(super) struct Shown(Mutex<Gate>);

#[derive(Default)]
struct Gate {
    routes: Routes,
    /// None until the app attaches one: a Frame before it goes nowhere.
    display: Option<Arc<dyn TerminalDisplay>>,
}

impl Shown {
    /// The views are shown on `display` from now on.
    pub fn attach(&self, display: Arc<dyn TerminalDisplay>) {
        lock(&self.0).display = Some(display);
    }

    /// A new page life: no view is routed any more, the display — if one
    /// is attached — forgets its own, and `then` runs before any feeder
    /// can show a Frame again.
    pub fn connect(&self, then: impl FnOnce()) {
        let mut gate = lock(&self.0);
        gate.step(Event::NewLife);
        if let Some(display) = &gate.display {
            display.connect();
        }
        then();
    }

    /// The page's views routed as `listed` lists them, each measured by
    /// its hole in `layout` and the stage's area there, and the views
    /// `layout` lets go forgotten, `layout` placed on the display — if one
    /// is attached — and the display forgetting each view let go that was
    /// routed, then `then` hands each terminal its listed views, as the
    /// routes lay them out, and the views let go: all before any feeder can
    /// show a Frame by the new routes, so the display has each layout
    /// before a Frame it shows, and no Frame of a view let go after.
    pub fn lay(
        &self,
        layout: Layout,
        listed: &[ViewTerminal],
        then: impl FnOnce(Laid, Vec<ViewId>),
    ) {
        let mut gate = lock(&self.0);
        let mut laid = Laid::new();
        let mut gone = Vec::new();
        let mut forgotten = Vec::new();
        let event = Event::Laid {
            listed: listed.to_vec(),
            shown: layout.shown.clone(),
            stage: layout.stage,
            gone: layout.gone.clone(),
        };
        for effect in gate.step(event) {
            match effect {
                Effect::Lay(each) => laid.extend(each),
                Effect::Gone(views) => gone.extend(views),
                Effect::Forget(view) => forgotten.push(view),
            }
        }
        if let Some(display) = &gate.display {
            display.place(layout);
            for view in forgotten {
                display.forget(view);
            }
        }
        then(laid, gone);
    }

    /// `session`'s terminal opens: `then` hands it its views as the last
    /// layout listed them — none if it listed none — before any layout can
    /// come between, so the terminal misses none. As in [`Shown::lay`],
    /// whatever `then` locks is locked inside this lock, never around it.
    pub fn opened<R>(&self, session: SessionId, then: impl FnOnce(Vec<Listed>) -> R) -> R {
        let gate = lock(&self.0);
        then(gate.routes.listed(session).to_vec())
    }

    /// The terminal `view` shows, if it is routed.
    pub fn route(&self, view: ViewId) -> Option<SessionId> {
        lock(&self.0).routes.route(view)
    }

    /// `then` run on `given` under the lock, unless the page let `view` go
    /// — `given` handed back then: whatever `then` sends a terminal is in
    /// its inbox before a layout that lets the view go can tell it so.
    pub fn unless_gone<T, R>(
        &self,
        view: ViewId,
        given: T,
        then: impl FnOnce(T) -> R,
    ) -> Result<R, T> {
        let gate = lock(&self.0);
        if gate.routes.gone(view) {
            return Err(given);
        }
        Ok(then(given))
    }

    /// `then` run under the lock while `view` shows `session`'s terminal:
    /// what that terminal tells of the view is told only while the view is
    /// its — never once the page let the view go, or a layout moved it.
    pub fn tell(&self, session: SessionId, view: ViewId, then: impl FnOnce()) {
        let gate = lock(&self.0);
        if gate.routes.routes(view, session) {
            then();
        }
    }

    /// `frame` is `view`'s latest, if `view` shows the terminal of its
    /// `source` and a display is attached: whether it was handed over.
    pub fn show(&self, view: ViewId, frame: Arc<Frame>, source: FrameSource) -> bool {
        let gate = lock(&self.0);
        let Some(display) = gate
            .display
            .as_ref()
            .filter(|_| gate.routes.routes(view, source.session))
        else {
            return false;
        };
        display.show(view, frame, source);
        true
    }

    /// What `view` was last drawn with, while `view` shows `session`'s
    /// terminal and what was drawn is that terminal's too: a view a layout
    /// moved keeps the Frame of the one before until its next is drawn.
    pub fn drawn(&self, session: SessionId, view: ViewId) -> Option<Drawn> {
        let gate = lock(&self.0);
        let display = gate
            .display
            .as_ref()
            .filter(|_| gate.routes.routes(view, session))?;
        display
            .drawn(view)
            .filter(|drawn| drawn.source.session == session)
    }

    /// `view` is gone with `session`'s terminal, if it shows that terminal
    /// and a display is attached.
    pub fn release(&self, session: SessionId, view: ViewId) {
        let gate = lock(&self.0);
        if let Some(display) = gate
            .display
            .as_ref()
            .filter(|_| gate.routes.routes(view, session))
        {
            display.release(view);
        }
    }

    /// `session`'s terminal is gone: no view is routed to it any more.
    pub fn forget(&self, session: SessionId) {
        lock(&self.0).step(Event::Forgot(session));
    }
}

impl Gate {
    /// `event` told to the routes: their state taken, and what they ask
    /// returned for the caller to carry out under the same lock.
    fn step(&mut self, event: Event) -> Vec<Effect> {
        let Next { state, effects } = routes::update(&self.routes, event);
        if let Some(state) = state {
            self.routes = state;
        }
        effects
    }
}
