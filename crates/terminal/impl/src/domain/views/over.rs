//! The link under a view's pointer that holds nothing: what of it is known,
//! and the record its reading waits for.
//!
//! - **One reading a view**, of the cell under the pointer last told. Where
//!   it came to is kept here ([`Over`]); the reading itself is with whoever
//!   reads ([`LinkRead`](crate::domain::under::LinkRead)), and the link it
//!   found is the row's.
//! - **A cell read is not read again** while the view is not drawn anew: its
//!   text is what it was. A view drawn anew asks again ([`Effect::Under`]),
//!   and so does a pointer on another cell.
//! - **A missing record** is asked for once. The reading that replaces one
//!   that waits takes over its request when it needs the same record; with
//!   no reading left to wait, the request is dropped ([`Effect::DropText`]).
//! - **No record is asked for in vain.** One that could not be read, or that
//!   is missing right after it was loaded, leaves the cell with no link, and
//!   is not asked for again until a reading does without it or the pointer
//!   leaves the text.
//! - **A press goes first.** While a word or a line of the selection is read
//!   ([`super::taking`]), or a click waits for its link ([`super::opening`]),
//!   none is looked for here; once neither is, what lies under the pointer is
//!   asked again.
//! - **An open frame** is not waited for: nothing of it is drawn, and the
//!   screen's change that closes it draws the view anew. The terminal's
//!   machine says how long that may take at most.

use keepdeck_fsm::{stay, to, Next};

use super::{Effect, ViewId, Views};
use crate::domain::frame::TextPoint;
use crate::domain::links::Found;
use crate::domain::pointer::Pointer;
use crate::domain::reads::{Priority, RequestId, Reserve};

/// How the reading of the link under a view's pointer stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Over {
    #[default]
    Idle,
    /// Read on this cell: what the row has is all there is.
    Told(TextPoint),
    /// On this cell it waits for a record.
    Waiting {
        cell: TextPoint,
        request: RequestId,
        reserve: Reserve,
    },
    /// It goes on now that this record is loaded.
    Loaded(Reserve),
    /// This cell takes a record that cannot be had.
    Refused { cell: TextPoint, reserve: Reserve },
}

/// What a reading of the link under a pointer came to, beside the link.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Came {
    /// This cell has the link told with the pointer, or none.
    Told(TextPoint),
    /// On this cell it takes this record first.
    Missing { cell: TextPoint, reserve: Reserve },
    /// Nothing that holds: there is no such cell, or the frame drawn does
    /// not show what is there now.
    Untold,
}

impl Over {
    /// Whether what is known of `cell` holds, or is waited for.
    fn holds(&self, cell: TextPoint) -> bool {
        match *self {
            Over::Told(at) | Over::Waiting { cell: at, .. } | Over::Refused { cell: at, .. } => {
                at == cell
            }
            Over::Idle | Over::Loaded(_) => false,
        }
    }

    /// The request nothing waits for any more once it stands as `now`.
    pub(super) fn dropped(&self, now: &Over) -> Option<RequestId> {
        match (*self, now) {
            (Over::Waiting { .. }, Over::Waiting { .. } | Over::Loaded(_)) => None,
            (Over::Waiting { request, .. }, _) => Some(request),
            _ => None,
        }
    }
}

impl Views {
    /// The link on `cell` under `view`'s pointer as far as it is known, none
    /// or not told yet alike; no answer when it is to be read.
    pub(crate) fn known(&self, view: ViewId, cell: TextPoint) -> Option<Option<Found>> {
        let row = self.rows.get(&view)?;
        let holds = row.over.holds(cell);
        holds.then(|| row.link.as_deref().cloned())
    }

    /// The request the reading of the link on `cell` of `view` waits for.
    pub(crate) fn awaited(&self, view: ViewId, cell: TextPoint) -> Option<RequestId> {
        match self.rows.get(&view)?.over {
            Over::Waiting {
                cell: at, request, ..
            } if at == cell => Some(request),
            _ => None,
        }
    }
}

/// The reading of the link under `view`'s `pointer` came to `came`: kept
/// while the pointer is still the last told and the text stands still.
pub(super) fn sought(
    state: &Views,
    view: ViewId,
    pointer: Pointer,
    came: Came,
) -> Next<Views, Effect> {
    let row = state
        .rows
        .get(&view)
        .filter(|row| row.hovering == Some(pointer) && row.glide.is_none());
    let Some(before) = row.map(|row| row.over) else {
        return stay();
    };
    let mut asks = None;
    let over = match came {
        Came::Untold => Over::Idle,
        Came::Told(cell) => Over::Told(cell),
        Came::Missing { cell, reserve } => match before {
            Over::Waiting {
                request,
                reserve: awaited,
                ..
            } if awaited == reserve => Over::Waiting {
                cell,
                request,
                reserve,
            },
            Over::Loaded(had) | Over::Refused { reserve: had, .. } if had == reserve => {
                Over::Refused { cell, reserve }
            }
            _ => {
                let request = RequestId(state.texts);
                asks = Some(Effect::ReadText {
                    view,
                    request,
                    reserve,
                    priority: Priority::Background,
                });
                Over::Waiting {
                    cell,
                    request,
                    reserve,
                }
            }
        },
    };
    if over == before {
        return stay();
    }
    let mut next = state.clone();
    if asks.is_some() {
        next.texts += 1;
    }
    if let Some(row) = next.rows.get_mut(&view) {
        row.over = over;
    }
    asks.into_iter().fold(to(next), Next::run)
}

/// The record `view`'s reading waits for by `request` is `loaded`, and it
/// goes on at once, or it cannot be read. A late answer changes nothing.
pub(super) fn recorded(
    state: &Views,
    view: ViewId,
    request: RequestId,
    loaded: bool,
) -> Next<Views, Effect> {
    let Some(row) = state.rows.get(&view) else {
        return stay();
    };
    let Over::Waiting {
        cell,
        request: awaited,
        reserve,
    } = row.over
    else {
        return stay();
    };
    let Some(pointer) = row.hovering.filter(|_| awaited == request) else {
        return stay();
    };
    let mut next = state.clone();
    if let Some(row) = next.rows.get_mut(&view) {
        row.over = if loaded {
            Over::Loaded(reserve)
        } else {
            Over::Refused { cell, reserve }
        };
    }
    let goes_on = loaded.then_some(Effect::GoOn {
        view,
        request,
        pointer,
    });
    goes_on.into_iter().fold(to(next), Next::run)
}
