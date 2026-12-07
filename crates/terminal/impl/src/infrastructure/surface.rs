//! The surface: the terminals' Frames, routed to the views the page shows
//! them in, on whatever display the window has
//! ([`crate::domain::display::TerminalDisplay`]). The page's layout says
//! which view shows which terminal; a terminal's Frame goes to each view the
//! last layout shows it in, and a view newly shown gets its terminal's
//! latest Frame at once, so it never waits for the terminal's next one. It
//! knows no platform and decides nothing: where and when a view shows is the
//! display's, what a terminal shows is its own.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use keepdeck_lifecycle_api::SessionId;
use serde::Deserialize;
use ts_rs::TS;

use super::render_loop::lock;
use crate::domain::display::TerminalDisplay;
use crate::domain::frame::Frame;
use crate::domain::layout::{Layout, ViewId};
use crate::domain::marker::{MarkerFormat, MARKER};
use crate::domain::terminal::Grid;

/// One shown view, as the page's layout sends it: the terminal it shows,
/// and its size in cells, which the page measures from its hole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct ViewTerminal {
    pub view: ViewId,
    pub session: SessionId,
    pub cols: u16,
    pub rows: u16,
}

impl ViewTerminal {
    /// The size the view's terminal is to have.
    pub fn grid(&self) -> Grid {
        Grid {
            cols: self.cols,
            rows: self.rows,
        }
    }
}

/// One window's terminals on its display. Any thread may call it; the
/// display hears what it is told in the order the calls took the surface.
pub struct Surface {
    display: Arc<dyn TerminalDisplay>,
    routes: Mutex<Routes>,
}

/// Which view shows which terminal, and what each terminal shows.
#[derive(Default)]
struct Routes {
    /// Each view's route, as the last layout that showed the view said it:
    /// kept while the view is hidden, since the display keeps that
    /// terminal's Frame for it until the terminal is released.
    views: BTreeMap<ViewId, Route>,
    /// Each terminal's latest Frame.
    latest: BTreeMap<SessionId, Arc<Frame>>,
}

/// The terminal a view shows, and whether the last layout shows the view.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Route {
    session: SessionId,
    shown: bool,
}

impl Surface {
    pub fn new(display: Arc<dyn TerminalDisplay>) -> Surface {
        Surface {
            display,
            routes: Mutex::default(),
        }
    }

    /// A new page life: the display's epochs start anew. Returns the marker
    /// the page renders.
    pub fn connect(&self) -> MarkerFormat {
        self.display.connect();
        MARKER
    }

    /// The page's layout, and the terminal each view it shows shows: the
    /// display places the layout, and each view newly shown — or shown with
    /// another terminal — gets its terminal's latest Frame.
    pub fn layout(&self, layout: Layout, terminals: &[ViewTerminal]) {
        let mut routes = lock(&self.routes);
        self.display.place(layout);
        let before = routes.views.clone();
        for route in routes.views.values_mut() {
            route.shown = false;
        }
        for terminal in terminals {
            let route = Route {
                session: terminal.session,
                shown: true,
            };
            routes.views.insert(terminal.view, route);
            let new = before.get(&terminal.view) != Some(&route);
            match routes.latest.get(&terminal.session) {
                Some(frame) if new => self.display.show(terminal.view, Arc::clone(frame)),
                _ => {}
            }
        }
    }

    /// `session`'s terminal shows `frame` now: kept as its latest, and shown
    /// in each view the last layout shows it in.
    pub fn frame(&self, session: SessionId, frame: Arc<Frame>) {
        let mut routes = lock(&self.routes);
        let showing = Route {
            session,
            shown: true,
        };
        for (view, route) in &routes.views {
            if *route == showing {
                self.display.show(*view, Arc::clone(&frame));
            }
        }
        routes.latest.insert(session, frame);
    }

    /// `session`'s terminal is gone: its latest Frame is forgotten, and
    /// every view that showed it last — shown or hidden — is released.
    pub fn release(&self, session: SessionId) {
        let mut routes = lock(&self.routes);
        routes.latest.remove(&session);
        let gone: Vec<ViewId> = routes
            .views
            .iter()
            .filter(|(_, route)| route.session == session)
            .map(|(view, _)| *view)
            .collect();
        for view in gone {
            routes.views.remove(&view);
            self.display.release(view);
        }
    }
}

#[cfg(test)]
mod tests;
