//! Which terminal each view shows: the one the page's layout of its
//! terminals listed it with — where a view listed twice is listed first —
//! until a later layout lists it with another, its terminal is forgotten,
//! or a new page life starts. A view no layout lists any more keeps its
//! terminal: hidden, it is still that terminal's. Only the terminal a view
//! is routed to shows anything in it, or lets it go ([`Routes::routes`]).
//!
//! Each layout is handed on as each terminal's listed views, none twice:
//! the terminals take the list as given. The routes keep each terminal's
//! views as the last layout listed them, until the next layout, the
//! terminal is forgotten, or a new page life starts — a terminal opened
//! after the layout that lists it takes its views from there
//! ([`Routes::listed`]), not from the next layout. The routes owe no work.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use keepdeck_fsm::{to, Next};
use keepdeck_lifecycle_api::SessionId;

use super::layout::{ViewId, ViewTerminal};
use super::terminal::Grid;

/// The terminal each routed view shows, and each terminal's views as the
/// last layout listed them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Routes {
    by_view: BTreeMap<ViewId, SessionId>,
    laid: Laid,
}

/// What reaches the routes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The page's layout of its terminals: these views, in its order, each
    /// with the terminal it shows and its size.
    Laid(Vec<ViewTerminal>),
    /// `session`'s terminal is gone.
    Forgot(SessionId),
    /// A new page life: its views are its own, and none is routed yet.
    NewLife,
}

/// Each terminal's listed views, in the layout's order, at the size each is
/// to show.
pub type Laid = BTreeMap<SessionId, Vec<(ViewId, Grid)>>;

/// What the routes ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Tell each terminal its views as laid out now, none listed twice — a
    /// terminal not named lists none.
    Lay(Laid),
}

impl Routes {
    /// The terminal `view` shows, if it is routed.
    pub fn route(&self, view: ViewId) -> Option<SessionId> {
        self.by_view.get(&view).copied()
    }

    /// Whether `view` shows `session`'s terminal.
    pub fn routes(&self, view: ViewId, session: SessionId) -> bool {
        self.route(view) == Some(session)
    }

    /// `session`'s views as the last layout listed them, in its order, at
    /// the size each is to show: none if it listed none, or `session`'s
    /// terminal was forgotten or a new page life started since.
    pub fn listed(&self, session: SessionId) -> &[(ViewId, Grid)] {
        self.laid.get(&session).map_or(&[], Vec::as_slice)
    }
}

/// What `event` does to the routes, and the effects it asks for.
pub fn update(state: &Routes, event: Event) -> Next<Routes, Effect> {
    match event {
        Event::Laid(listed) => {
            let mut next = state.clone();
            let mut laid = Laid::new();
            let mut seen = BTreeSet::new();
            for view in listed.iter().filter(|view| seen.insert(view.view)) {
                next.by_view.insert(view.view, view.session);
                laid.entry(view.session)
                    .or_default()
                    .push((view.view, view.grid()));
            }
            next.laid = laid.clone();
            to(next).run(Effect::Lay(laid))
        }
        Event::Forgot(session) => {
            let mut next = state.clone();
            next.by_view.retain(|_, routed| *routed != session);
            next.laid.remove(&session);
            to(next)
        }
        Event::NewLife => to(Routes::default()),
    }
}
