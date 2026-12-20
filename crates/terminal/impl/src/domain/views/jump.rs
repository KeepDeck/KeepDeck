//! Where a thumb dragged to a share of its way puts a view: the one rule
//! from the share and the rows held to the row at the view's top. A view put
//! there stands at that row's top, with no part of it above the edge.
//!
//! The share stays with the view as its [`Intent`] until the view stands
//! there, and with it what the exact height said of it, once it is counted.
//! Whether a view waits for a height follows from its state alone
//! ([`Views::wanted`]); what changed of that from one state to the next is
//! told to the queue of counts ([`told`]).

use keepdeck_fsm::{stay, to, Next};
use keepdeck_vt::{ExactRows, ExactTarget, RenderView, RowId, SeekFrom, SeekResult, TargetRow};

use super::relative::{self, Progress, Walked};
use super::{tinting, Attempt, Draw, Effect, FrameRead, Position, ViewId, Views};
use crate::domain::jumps;

/// How much of the history's height the share takes to be placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Jump {
    /// The oldest row held. Only whether the view has any way to go is
    /// needed: seating there steps no further than one row more than the
    /// view shows.
    Start,
    /// The bottom, whatever is held: the view follows.
    Follow,
    /// A row between them: `land` takes every row held, counted to the end.
    /// No estimate stands in for it.
    Counted,
}

impl Jump {
    /// Sorts `down`, the share of the way from the top; out of its bounds
    /// it is the nearer one, and one that is no number is the top.
    pub(crate) fn to(down: f64) -> Self {
        if down >= 1.0 {
            Self::Follow
        } else if down > 0.0 {
            Self::Counted
        } else {
            Self::Start
        }
    }
}

/// Where the share puts the view among the rows held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Landing {
    /// At the bottom's top, or with no way to go: it follows the output.
    Follow,
    /// Pinned to this row from the oldest, at its top.
    Row(u64),
}

/// Where `down` puts a view of `rows` rows over the `held` ones.
pub(crate) fn land(down: f64, held: u64, rows: u16) -> Landing {
    let bottom = bottom(held, rows);
    let index = index(down, bottom);
    if index < bottom {
        Landing::Row(index)
    } else {
        Landing::Follow
    }
}

/// The row a view of `rows` rows at the bottom of `held` ones has at its
/// top: 0 when it shows them all.
pub(super) fn bottom(held: u64, rows: u16) -> u64 {
    held.saturating_sub(u64::from(rows.max(1)))
}

/// The row `down` of the way from the oldest to `bottom`.
pub(super) fn index(down: f64, bottom: u64) -> u64 {
    (down.clamp(0.0, 1.0) * bottom as f64).round() as u64
}

/// Where the person's thumb takes a view, until the view stands there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Intent {
    /// How far down the rows above the bottom's, as a share of them.
    down: f64,
    /// What the exact height said of it.
    found: Option<Found>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Found {
    /// The screen's revision it was said at, and holds at.
    revision: u64,
    place: Place,
    /// The row the place came to, once its line has left the live screen:
    /// output moves it no more, and it is not looked for again.
    top: Option<RowId>,
}

/// Where an intent seats its view.
pub(super) enum Landed {
    Seat(Walked<Progress>),
    /// Its height is not counted yet.
    Unanswered,
    /// Its row cannot be told.
    Refused,
}

impl Intent {
    pub(super) fn to(down: f64) -> Self {
        Self { down, found: None }
    }

    pub(super) fn down(&self) -> f64 {
        self.down
    }

    /// Drops the place found for another attempt, or at another revision
    /// than `revision`.
    pub(super) fn refresh(&mut self, renewed: bool, revision: u64) {
        self.found = self
            .found
            .filter(|found| !renewed && found.revision == revision);
    }

    /// Whether output may still move the row it found.
    pub(super) fn shifts(&self) -> bool {
        self.found
            .is_some_and(|found| matches!(found.place, Place::Row(_)) && found.top.is_none())
    }

    /// Seats `draw`'s view at `revision` of the screen, a whole row at its
    /// top, whatever it owes. The ends of the track take no count. A missing
    /// record leaves the same row to look for.
    pub(super) fn seat(
        &mut self,
        screen: &RenderView<'_>,
        draw: &Draw,
        wipes: u64,
        revision: u64,
        progress: Option<Progress>,
    ) -> Landed {
        let place = match Jump::to(self.down) {
            Jump::Start => Place::Oldest,
            Jump::Follow => Place::Follow,
            Jump::Counted => {
                // The screen may have been observed anew since the last
                // update dropped what no longer holds.
                match self.found.filter(|found| found.revision == revision) {
                    Some(found) => found.place,
                    None => return Landed::Unanswered,
                }
            }
        };
        let from = match place {
            Place::Follow => {
                return Landed::Seat(Walked::Ready(draw.seated(Position::Follow)));
            }
            Place::Oldest => SeekFrom::First,
            Place::Row(_) => match self.row(screen) {
                TargetRow::Found(top) => SeekFrom::Row(top),
                TargetRow::Lost => SeekFrom::First,
                TargetRow::Unknown => return Landed::Refused,
                TargetRow::Need(need) => {
                    return Landed::Seat(Walked::Need {
                        need,
                        progress: Progress::landing(SeekFrom::First, wipes),
                    });
                }
            },
        };
        Landed::Seat(relative::land(screen, draw, wipes, from, progress))
    }

    /// Where the chosen row is now.
    fn row(&mut self, screen: &RenderView<'_>) -> TargetRow {
        let Some(found) = &mut self.found else {
            return TargetRow::Unknown;
        };
        if let Some(top) = found.top {
            return if top.line < screen.first() {
                TargetRow::Lost
            } else {
                TargetRow::Found(top)
            };
        }
        let Place::Row(target) = &mut found.place else {
            return TargetRow::Unknown;
        };
        let row = screen.target_row(target);
        if let TargetRow::Found(top) = row {
            found.top = Some(top).filter(|&top| stored(screen, top));
        }
        row
    }
}

/// Whether no part of `row`'s line is on the live screen.
fn stored(screen: &RenderView<'_>, row: RowId) -> bool {
    let back = i64::try_from(screen.visible_rows()).map_or(i64::MIN, |rows| 1 - rows);
    match screen.step(SeekFrom::Last, back) {
        SeekResult::Reached { position, .. } => row.line < position.line,
        SeekResult::Need { .. } | SeekResult::Lost | SeekResult::Empty => false,
    }
}

/// Where the exact height puts a view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// At the top of this row, wherever it is by the time it is shown.
    Row(ExactTarget),
    /// At the oldest row held: the one chosen left.
    Oldest,
    /// At the bottom, following the output.
    Follow,
}

/// What became of the height a view waited for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Placed(Place),
    /// It cannot be told: the view stays as it is shown.
    Refused,
}

/// A view's wait for the exact height, as it stands now. An answer names the
/// one it is for, and is taken only while the view still waits so.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wanted {
    pub view: ViewId,
    pub attempt: Attempt,
    pub revision: u64,
    pub cols: u16,
    /// The share to place by the height.
    pub down: f64,
}

impl Views {
    /// What `view` waits for the exact height with, answered already or not:
    /// while it is shown, its thumb is between the ends of its track, and
    /// the screen has a history.
    pub(crate) fn wanted(&self, view: ViewId) -> Option<Wanted> {
        let row = self.rows.get(&view).filter(|_| self.shown(view))?;
        let down = row.jump?.down;
        let main = !self.buffer.is_some_and(|(alt, _)| alt);
        (main && Jump::to(down) == Jump::Counted).then_some(Wanted {
            view,
            attempt: row.attempt,
            revision: self.geometry.revision,
            cols: row.grid.cols,
            down,
        })
    }

    /// Where the height just counted, `rows`, puts the view that waits for it
    /// as `wanted`, at the height it has now; none if the row cannot be told.
    pub(crate) fn place(&self, wanted: &Wanted, rows: &ExactRows<'_>) -> Option<Place> {
        let shown = self.rows.get(&wanted.view)?.grid.rows;
        match land(wanted.down, rows.rows(), shown) {
            Landing::Follow => Some(Place::Follow),
            Landing::Row(index) => rows.target(index).map(Place::Row),
        }
    }

    /// Whether where the exact height puts `view` is known.
    pub(super) fn placed(&self, view: ViewId) -> bool {
        self.rows
            .get(&view)
            .and_then(|row| row.jump)
            .is_some_and(|intent| intent.found.is_some())
    }

    /// Ends `view`'s jump as its row cannot be told, outside an update: the
    /// view has another target then, which nothing draws yet.
    pub(super) fn refuse(&mut self, view: ViewId) {
        let attempt = self.attempt();
        if let Some(row) = self.rows.get_mut(&view) {
            row.jump = None;
            row.renew(attempt);
            row.read = FrameRead::Idle;
            row.corners.forgive();
            row.tinting.forgive();
        }
    }
}

/// The exact height's `answer` to `wanted`: a place is kept with the intent,
/// for the same attempt, and the view drawn there — by the screen's change
/// that ends it while an update is held. A refusal ends the intent alone,
/// with nothing drawn and what the view owes still owed, but for a hit that
/// waited to be shown from there: it is shown from where the view stands.
pub(super) fn answered(state: &Views, wanted: Wanted, answer: Answer) -> Next<Views, Effect> {
    if state.wanted(wanted.view) != Some(wanted) {
        // Of another share, width, attempt or screen, or of no wait at all.
        return stay();
    }
    let mut next = state.clone();
    let Some(row) = next.rows.get_mut(&wanted.view) else {
        return stay();
    };
    let Answer::Placed(place) = answer else {
        row.jump = None;
        return if row.reveal.is_some() {
            next.drawn([wanted.view])
        } else {
            to(next)
        };
    };
    row.jump = Some(Intent {
        down: wanted.down,
        found: Some(Found {
            revision: wanted.revision,
            place,
            top: None,
        }),
    });
    // What was read, or could not be, for a place found before it on another
    // screen says nothing of this one. The draw may take over that read, so
    // it is withdrawn after.
    let read = row.read.cancel(wanted.view);
    row.read = FrameRead::Idle;
    row.corners.forgive();
    row.tinting = tinting::Tinting::default();
    row.gathering = None;
    row.reseated = false;
    read.into_iter().fold(next.drawn([wanted.view]), Next::run)
}

/// What the queue of counts is told as the views go from `before` to
/// `after`: each view that waits no more, and each that waits anew — for
/// another target, or with the place found for it gone. A view drawn again
/// as it was tells nothing, and one that waits on is never told to leave
/// first.
pub(crate) fn told(before: &Views, after: &Views) -> Vec<jumps::Event> {
    let gone = before
        .rows
        .keys()
        .filter(|&view| !after.rows.contains_key(view));
    after
        .rows
        .keys()
        .chain(gone)
        .filter_map(|&view| match (before.wanted(view), after.wanted(view)) {
            (Some(_), None) => Some(jumps::Event::Unwanted(view)),
            (was, Some(now))
                if was.map(|was| was.attempt) != Some(now.attempt)
                    || (before.placed(view) && !after.placed(view)) =>
            {
                Some(jumps::Event::Wanted {
                    view,
                    cols: now.cols,
                })
            }
            _ => None,
        })
        .collect()
}
