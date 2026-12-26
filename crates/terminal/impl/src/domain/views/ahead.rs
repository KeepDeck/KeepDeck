//! The record a view comes to next if it moves on the way it moved last:
//! which way that is, and the one request for it.
//!
//! - **After a frame, the way it went.** A view just seated looks on the way
//!   it moved to stand there, or else the way it glides
//!   ([`Effect::LookAhead`]). One at the bottom, one its thumb or its search
//!   took somewhere, and one drawn again where it stood look nowhere. It
//!   looks from the edge of the very frame it was seated for, and no further
//!   than the record there and, close to its end, the one after it
//!   ([`Views::look_ahead`]).
//! - **One request a view**, for one record whole. While the view moves on
//!   the same way it stays, the next frame not shown yet. It is withdrawn
//!   once the view turns back, is taken elsewhere or comes to the bottom,
//!   and once nothing is missing that way any more.
//! - **No record twice in a row.** One asked for is not asked for again,
//!   loaded or not, until another one is: pushed out of memory, it is read
//!   when a frame needs it. A view hidden, of another size or on another
//!   screen starts anew.
//! - **A frame's own read goes first.** Once the frame needs all of the same
//!   record, the request here is withdrawn after the frame's is made, so the
//!   read they share goes on.
//! - **Nothing shown depends on it.** Its answer draws nothing and leaves the
//!   frame's read as it is; an answer to a request withdrawn is for no one.

use keepdeck_fsm::{stay, to, Next};
use keepdeck_vt::{Need, ReadKind, RenderView, Toward};

use super::{Attempt, Effect, Event, Position, Row, ViewId, Views};
use crate::domain::reads::{RequestId, Reserve};

/// How many heights of a view, a line taken for a row, the record at its
/// frame's edge has left at most when the one after it is looked at too.
const NEAR: usize = 2;

/// The record last asked for ahead of a view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ahead {
    toward: Toward,
    record: Reserve,
    /// None once it is answered, or not waited for any more.
    request: Option<RequestId>,
    /// The screen's revision it was asked at, and holds at.
    revision: u64,
}

/// The way `points` go, positive down.
fn way(points: f64) -> Option<Toward> {
    if points > 0.0 {
        Some(Toward::Newer)
    } else if points < 0.0 {
        Some(Toward::Older)
    } else {
        None
    }
}

impl Row {
    fn gliding(&self) -> Option<Toward> {
        way(self.glide?.segment.v0)
    }

    /// The way to look once it is seated, `used` points down from where it
    /// stood; none for one at the bottom.
    pub(super) fn heading(&self, used: f64) -> Option<Toward> {
        if self.position == Position::Follow {
            return None;
        }
        way(used).or_else(|| self.gliding())
    }

    /// Withdraws its request if its new target, after the one it had as
    /// `old`, lies another way than the request.
    pub(super) fn turn_ahead(&mut self, old: &Row) {
        // Owed from another place, it says the way by itself.
        let owed = if self.position == old.position {
            old.owed
        } else {
            0.0
        };
        let turned = |toward| {
            let way = self.gliding().or_else(|| way(self.owed - owed));
            way.is_some_and(|way| way != toward)
        };
        let taken = self.jump.is_some() || self.reveal.is_some();
        if self.ahead.is_some_and(|ahead| taken || turned(ahead.toward)) {
            self.withdraw_ahead();
        }
    }

    /// Asks for nothing any more; what was answered is still known.
    pub(super) fn withdraw_ahead(&mut self) {
        self.ahead = self.ahead.filter(|ahead| ahead.request.is_none());
    }

    /// Forgets what was asked at another revision than `revision`.
    pub(super) fn keep_ahead(&mut self, revision: u64) {
        self.ahead = self.ahead.filter(|ahead| ahead.revision == revision);
    }

    /// The request its frame takes over by asking for `need`.
    pub(super) fn hand_over(&mut self, need: Need) -> Option<RequestId> {
        self.ahead
            .as_mut()
            .filter(|ahead| need.kind == ReadKind::Full && ahead.record == need.reserve)?
            .request
            .take()
    }

    /// Its request dropped once it stands as `now`, or is gone.
    pub(super) fn drops_ahead(&self, view: ViewId, now: Option<&Row>) -> Option<Effect> {
        let request = self.ahead?.request?;
        now.is_none_or(|row| row.ahead.is_none())
            .then_some(Effect::CancelAhead { view, request })
    }
}

impl Views {
    /// What a view finds past its frame `toward` older or newer lines of the
    /// `screen` last observed: the answer to [`Effect::LookAhead`]. None when
    /// the frame seated under `attempt` is not the one on screen.
    pub(crate) fn look_ahead(
        &self,
        screen: &RenderView<'_>,
        view: ViewId,
        attempt: Attempt,
        toward: Toward,
    ) -> Option<Event> {
        let row = self.rows.get(&view)?;
        let published = row.published.as_ref()?;
        if !published.is_of(attempt, self.geometry.revision) {
            return None;
        }
        let near = NEAR * usize::from(row.grid.rows);
        let need = published
            .beyond(toward)
            .and_then(|line| screen.missing_ahead(line, toward, near));
        Some(Event::Ahead {
            view,
            attempt,
            toward,
            record: need.map(|need| need.reserve),
        })
    }
}

/// Past the frame `view` was seated for under `attempt`, `record` is the
/// first one missing `toward` where it looked, or none is.
pub(super) fn looked(
    state: &Views,
    view: ViewId,
    attempt: Attempt,
    toward: Toward,
    record: Option<Reserve>,
) -> Next<Views, Effect> {
    let row = state.rows.get(&view).filter(|row| row.attempt == attempt);
    let Some(row) = row.filter(|_| state.shown(view)) else {
        return stay();
    };
    let (ahead, effect) = match (record, row.ahead) {
        (Some(record), Some(ahead)) if ahead.record == record => return stay(),
        (Some(record), _) => {
            let request = RequestId(state.aheads);
            let ahead = Ahead {
                toward,
                record,
                request: Some(request),
                revision: state.geometry.revision,
            };
            // In place of the request before, which needs no withdrawal.
            let effect = Effect::ReadAhead {
                view,
                request,
                record,
            };
            (ahead, effect)
        }
        (None, Some(ahead)) => {
            let Some(request) = ahead.request else {
                return stay();
            };
            let ahead = Ahead {
                request: None,
                ..ahead
            };
            (ahead, Effect::CancelAhead { view, request })
        }
        (None, None) => return stay(),
    };
    let mut next = state.clone();
    if record.is_some() {
        next.aheads += 1;
    }
    if let Some(row) = next.rows.get_mut(&view) {
        row.ahead = Some(ahead);
    }
    to(next).run(effect)
}

/// `view`'s `request` is answered: its record is loaded, or cannot be read.
pub(super) fn answered(state: &Views, view: ViewId, request: RequestId) -> Next<Views, Effect> {
    let mut next = state.clone();
    let ahead = next.rows.get_mut(&view).and_then(|row| row.ahead.as_mut());
    let Some(ahead) = ahead.filter(|ahead| ahead.request == Some(request)) else {
        return stay();
    };
    ahead.request = None;
    to(next)
}
