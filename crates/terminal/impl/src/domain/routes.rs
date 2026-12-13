//! Which terminal each view shows: the one the page's layout of its
//! terminals listed it with — where a view listed twice is listed first —
//! until a later layout lists it with another, its terminal is forgotten,
//! the page lets it go, or a new page life starts. A view no layout lists
//! any more keeps its terminal: hidden, it is still that terminal's. Only
//! the terminal a view is routed to shows anything in it, or lets it go
//! ([`Routes::routes`]).
//!
//! A view the page lets go — its hole left the page, not hidden — is gone
//! for the rest of the page life ([`Routes::gone`]): its route goes in the
//! layout that says so, every terminal hears it is gone, the display
//! forgets it if it was routed, and no later layout routes or lists it
//! again.
//! The page hands its views ids out ascending and never twice, so the gone
//! ones are kept as runs of ids that follow one another: as many as the
//! holes still on the page split them into, not one per view let go.
//!
//! Each layout is handed on as each terminal's listed views, none twice,
//! each with what its cells are counted from: a tile's hole by its form at
//! the stage's area, when the layout has both — the form and the area the
//! tile's first size was counted from — any other by its box; a view with
//! no hole in the layout is listed to none. The terminals take the list as
//! given. The routes keep each terminal's
//! views as the last layout listed them, until the next layout, the
//! terminal is forgotten, or a new page life starts — a terminal opened
//! after the layout that lists it takes its views from there
//! ([`Routes::listed`]), not from the next layout. The routes owe no work.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use keepdeck_fsm::{to, Next};
use keepdeck_lifecycle_api::SessionId;
use keepdeck_terminal_api::StageArea;

use super::layout::{CssRect, Listed, Measure, Placed, ViewId, ViewTerminal};

/// The terminal each routed view shows, each terminal's views as the last
/// layout listed them, and the views the page let go in this page life.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Routes {
    by_view: BTreeMap<ViewId, SessionId>,
    laid: Laid,
    /// The views let go, as runs of ids that follow one another: each
    /// run's first id and its last.
    gone: BTreeMap<u64, u64>,
}

/// What reaches the routes.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The page's layout of its terminals: the views `listed`, in its
    /// order, each with the terminal it shows, its hole's form if it is a
    /// tile's and whether it takes input — the holes `shown`, the stage's
    /// area and the views it let go since its layout before.
    Laid {
        listed: Vec<ViewTerminal>,
        shown: Vec<Placed>,
        stage: Option<StageArea>,
        gone: Vec<ViewId>,
    },
    /// `session`'s terminal is gone.
    Forgot(SessionId),
    /// A new page life: its views are its own, none is routed yet, and none
    /// is gone.
    NewLife,
}

/// Each terminal's listed views, in the layout's order, each with what its
/// cells are counted from, each taking input or not.
pub type Laid = BTreeMap<SessionId, Vec<Listed>>;

/// What the routes ask: none waits on another, and in any order they end
/// alike — a terminal forgets a view gone whether it hears its new views
/// before or after, and none of them lists one.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Tell each terminal its views as laid out now, none listed twice — a
    /// terminal not named lists none.
    Lay(Laid),
    /// Tell every terminal these views are gone: each forgets whatever it
    /// holds of them. Asked only when a layout lets a view go.
    Gone(Vec<ViewId>),
    /// The display forgets this view: it was routed until the page let it
    /// go.
    Forget(ViewId),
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

    /// `session`'s views as the last layout listed them, in its order, each
    /// with what its cells are counted from: none if it listed none, or
    /// `session`'s terminal was forgotten or a new page life started since.
    pub fn listed(&self, session: SessionId) -> &[Listed] {
        self.laid.get(&session).map_or(&[], Vec::as_slice)
    }

    /// Whether the page let `view` go in this page life.
    pub fn gone(&self, view: ViewId) -> bool {
        self.gone
            .range(..=view.0)
            .next_back()
            .is_some_and(|(_, &last)| last >= view.0)
    }

    /// `view` kept as gone: a run it follows or precedes takes it, and two
    /// runs it joins become one.
    fn let_go(&mut self, view: ViewId) {
        if self.gone(view) {
            return;
        }
        let id = view.0;
        let before = id.checked_sub(1).and_then(|last| {
            let (&first, &end) = self.gone.range(..=last).next_back()?;
            (end == last).then_some(first)
        });
        let after = id.checked_add(1).and_then(|next| self.gone.remove(&next));
        let first = before.unwrap_or(id);
        self.gone.insert(first, after.unwrap_or(id));
    }
}

/// What `event` does to the routes, and the effects it asks for.
pub fn update(state: &Routes, event: Event) -> Next<Routes, Effect> {
    match event {
        Event::Laid {
            listed,
            shown,
            stage,
            gone,
        } => {
            let mut next = state.clone();
            for &view in &gone {
                next.let_go(view);
            }
            let forgotten: Vec<ViewId> = gone
                .iter()
                .filter(|&&view| next.by_view.remove(&view).is_some())
                .copied()
                .collect();
            let mut laid = Laid::new();
            let mut seen = BTreeSet::new();
            // A view let go is never routed again: the gone wins.
            let routed: Vec<&ViewTerminal> = listed
                .iter()
                .filter(|view| !next.gone(view.view) && seen.insert(view.view))
                .collect();
            for view in routed {
                next.by_view.insert(view.view, view.session);
                let Some(hole) = shown.iter().find(|placed| placed.view == view.view) else {
                    continue;
                };
                let listed = Listed {
                    view: view.view,
                    measure: measure(view, &hole.rect, stage),
                    input: view.input,
                };
                laid.entry(view.session).or_default().push(listed);
            }
            next.laid = laid.clone();
            let told = (!gone.is_empty()).then_some(Effect::Gone(gone));
            let effects = told
                .into_iter()
                .chain(forgotten.into_iter().map(Effect::Forget));
            effects.fold(to(next).run(Effect::Lay(laid)), Next::run)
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

/// What `view`'s cells are counted from, its hole at `rect`: its form at
/// the stage's area when it has a form and the layout an area, its box
/// otherwise.
fn measure(view: &ViewTerminal, rect: &CssRect, stage: Option<StageArea>) -> Measure {
    match (view.form, stage) {
        (Some(form), Some(area)) => Measure::Form { form, area },
        _ => Measure::Rect {
            width: rect.width,
            height: rect.height,
        },
    }
}
