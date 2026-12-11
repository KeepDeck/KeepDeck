//! Where the terminals' views are shown: the display, once one is attached,
//! and which terminal each view shows — the routes' machine
//! ([`crate::domain::routes`]), stepped here. A feeder shows a Frame in a
//! view, or lets a view go, only while the view is routed to its terminal —
//! the route read and the display called under one lock, so no layout that
//! moves the view and no new page life comes between the two; the page's
//! layout is placed on the display under the same lock, as its routes are
//! stepped — and a view the page let go is let go there in the same step —
//! so place, connect, show and release reach the display in the order they
//! were decided. It decides nothing: which view shows which terminal, and
//! which is gone, is the routes'.

use std::sync::{Arc, Mutex};

use keepdeck_fsm::Next;
use keepdeck_lifecycle_api::SessionId;

use crate::domain::display::TerminalDisplay;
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

    /// The page's views routed as `listed` lists them and the views
    /// `layout` lets go forgotten, `layout` placed on the display — if one
    /// is attached — and the display letting go of each view let go that
    /// was routed, then `then` hands each terminal its listed views, as the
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
        let mut released = Vec::new();
        let event = Event::Laid {
            listed: listed.to_vec(),
            gone: layout.gone.clone(),
        };
        for effect in gate.step(event) {
            match effect {
                Effect::Lay(each) => laid.extend(each),
                Effect::Gone(views) => gone.extend(views),
                Effect::Release(view) => released.push(view),
            }
        }
        if let Some(display) = &gate.display {
            display.place(layout);
            for view in released {
                display.release(view);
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

    /// `frame` is `view`'s latest, if `view` shows `session`'s terminal and
    /// a display is attached.
    pub fn show(&self, session: SessionId, view: ViewId, frame: Arc<Frame>) {
        let gate = lock(&self.0);
        if let Some(display) = gate
            .display
            .as_ref()
            .filter(|_| gate.routes.routes(view, session))
        {
            display.show(view, frame);
        }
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
