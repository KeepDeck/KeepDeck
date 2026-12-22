//! The link a click asks of a view: what its reading waits for, and when it is
//! over.
//!
//! - **A click is a press of its own**, though the view hears no other of it.
//!   It ends the click before it, and the reading of a word or a line for the
//!   selection ([`super::taking`]), which stays as it is shown. No link under
//!   the pointer is looked for until it is answered ([`super::over`]).
//! - **It is answered once** ([`Effect::Opened`]): with the link, or with none
//!   when there is none, what was drawn is not there any more or cannot be
//!   read, or the click is over. A press ends it, as do another click, a switch
//!   of the screens, the screen's fall, a view hidden, gone or turned to show
//!   another place; that answer comes before anything else is read for the
//!   view.
//! - **A link that goes on past the frame** was not seen whole as it is: it is
//!   opened only when it is the very one the view showed under the pointer as
//!   the click came, by its address, its kind and its cells. That one alone
//!   opens nothing: the text is always read anew.
//! - **What it waits for** is a record, which comes or is refused, or the
//!   close of an open frame, no longer than [`OPEN_WAIT`] from the first one:
//!   no later frame gives it more, and no wait for a record is cut by that.

use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next};

use super::taking::Waits;
use super::{Effect, ViewId, Views};
use crate::domain::links::{Found, Link};
use crate::domain::reads::{Priority, RequestId, Reserve};
use crate::domain::under::LinkTold;

/// How long a click waits for open frames to close, from the first on.
pub const OPEN_WAIT: Duration = Duration::from_secs(1);

/// One click, of one terminal's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClickId(pub u64);

/// What the reading for a click came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Came {
    /// It takes this record first.
    Missing(Reserve),
    /// It takes the close of the frame first.
    Open,
    Told(Option<LinkTold>),
    /// What was drawn is not there any more, or nothing tells what was.
    Untold,
}

/// A click that is not answered.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Opening {
    click: ClickId,
    /// The link shown under the pointer as it came.
    shown: Option<Arc<Found>>,
    waits: Waits,
    patience: Patience,
}

/// Of [`OPEN_WAIT`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Patience {
    /// No frame was open yet.
    Whole,
    Running,
    Out,
}

impl Opening {
    pub(super) fn click(&self) -> ClickId {
        self.click
    }

    /// The request it waits for.
    pub(super) fn request(&self) -> Option<RequestId> {
        self.waits.request()
    }

    /// Whether its time for open frames runs.
    pub(super) fn runs_out(&self) -> bool {
        self.patience == Patience::Running
    }
}

impl Views {
    /// Whether `click` on `view` is still to be answered.
    pub(crate) fn opens(&self, view: ViewId, click: ClickId) -> bool {
        self.opening(view, click).is_some()
    }

    fn opening(&self, view: ViewId, click: ClickId) -> Option<&Opening> {
        let opening = self.rows.get(&view)?.opening.as_ref();
        opening.filter(|opening| opening.click == click)
    }

    /// `view`'s click standing as `opening` now.
    fn opened(&self, view: ViewId, opening: Option<Opening>) -> Next<Views, Effect> {
        let mut next = self.clone();
        if let Some(row) = next.rows.get_mut(&view) {
            row.opening = opening;
        }
        to(next)
    }
}

/// `click` over on `view`, with the `link` it opens.
fn over(
    state: &Views,
    view: ViewId,
    click: ClickId,
    link: Option<Link>,
) -> Next<Views, Effect> {
    let answered = Effect::Opened { click, link };
    state.opened(view, None).run(answered)
}

/// `click` on `view` asks for its link: what was read for a press before it
/// is over.
pub(super) fn clicked(state: &Views, view: ViewId, click: ClickId) -> Next<Views, Effect> {
    let mut next = state.clone();
    let row = next.rows.get_mut(&view).filter(|_| state.shown(view));
    let Some(row) = row else {
        return stay().run(Effect::Opened { click, link: None });
    };
    row.taking = None;
    row.over = super::over::Over::Idle;
    row.opening = Some(Opening {
        click,
        shown: row.link.clone(),
        waits: Waits::Going(None),
        patience: Patience::Whole,
    });
    to(next)
}

/// The reading for `click` on `view` came to `came`.
pub(super) fn came(
    state: &Views,
    view: ViewId,
    click: ClickId,
    came: Came,
) -> Next<Views, Effect> {
    let Some(before) = state.opening(view, click) else {
        return stay();
    };
    match came {
        Came::Told(told) => {
            let seen =
                |told: &LinkTold| told.whole || before.shown.as_deref() == Some(&told.found);
            let link = told.filter(seen).map(|told| told.found.link);
            over(state, view, click, link)
        }
        Came::Untold => over(state, view, click, None),
        Came::Open if before.patience == Patience::Out => over(state, view, click, None),
        Came::Open => state.opened(
            view,
            Some(Opening {
                waits: Waits::Frame,
                patience: Patience::Running,
                ..before.clone()
            }),
        ),
        // It was loaded just now, and is not there.
        Came::Missing(reserve) if before.waits == Waits::Going(Some(reserve)) => {
            over(state, view, click, None)
        }
        Came::Missing(reserve) => {
            let request = RequestId(state.texts);
            let waiting = Opening {
                waits: Waits::Record { request, reserve },
                ..before.clone()
            };
            let mut next = state.opened(view, Some(waiting));
            if let Some(state) = &mut next.state {
                state.texts += 1;
            }
            next.run(Effect::ReadText {
                view,
                request,
                reserve,
                priority: Priority::Visible,
            })
        }
    }
}

/// The record `view`'s click waits for by `request` is `loaded`, and its
/// reading goes on, or it cannot be read; none when it waits for another.
pub(super) fn recorded(
    state: &Views,
    view: ViewId,
    request: RequestId,
    loaded: bool,
) -> Option<Next<Views, Effect>> {
    let before = state.rows.get(&view)?.opening.as_ref()?;
    let Waits::Record {
        request: awaited,
        reserve,
    } = before.waits
    else {
        return None;
    };
    if awaited != request {
        return None;
    }
    let click = before.click;
    if !loaded {
        return Some(over(state, view, click, None));
    }
    let going = Opening {
        waits: Waits::Going(Some(reserve)),
        ..before.clone()
    };
    let next = state.opened(view, Some(going));
    Some(next.run(Effect::GoOpen { view, click }))
}

/// The frame is closed: every click on `views` that waited for that goes on.
pub(super) fn closed(views: &mut Views) -> Vec<Effect> {
    let mut going = Vec::new();
    for (&view, row) in &mut views.rows {
        if let Some(opening) = &mut row.opening {
            if opening.waits == Waits::Frame {
                opening.waits = Waits::Going(None);
                let click = opening.click;
                going.push(Effect::GoOpen { view, click });
            }
        }
    }
    going
}

/// `click`'s time for open frames is out: it is over if it waits for one, and
/// waits for none after.
pub(super) fn lapsed(state: &Views, view: ViewId, click: ClickId) -> Next<Views, Effect> {
    match state.opening(view, click) {
        Some(before) if before.runs_out() => {
            if before.waits == Waits::Frame {
                return over(state, view, click, None);
            }
            let out = Opening {
                patience: Patience::Out,
                ..before.clone()
            };
            state.opened(view, Some(out))
        }
        _ => stay(),
    }
}
