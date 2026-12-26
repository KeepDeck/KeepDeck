//! Where a thumb dragged to a share of its way puts a view: the one rule
//! from the share and the rows held to the row at the view's top. A view put
//! there stands at that row's top, with no part of it above the edge.
//!
//! The thumb is drawn by an estimate of the height, so the share it is
//! grabbed at is not that of the row the view shows. A drag is led from that
//! row ([`Grabbed`]): it stays at the share of the grab, and the ways from it
//! to the ends of the track are those to the oldest row and to the bottom.
//!
//! The share stays with the view as its [`Intent`] until the view stands
//! there, and with it what the exact height said of it, once it is counted.
//! Each wipe of the history has it counted anew, or the row found looked for
//! again, and the view shows no new frame meanwhile: only so many of them
//! are waited out ([`RECOUNTS`]).
//! Whether a view waits for a height follows from its state alone
//! ([`Views::wanted`]); what changed of that from one state to the next is
//! told to the queue of counts ([`told`]).

use keepdeck_fsm::{stay, Next};
use keepdeck_vt::{
    ExactRows, ExactTarget, LineNo, RenderView, RowId, SeekFrom, SeekResult, TargetRow,
};

use super::relative::{self, Progress, Walked};
use super::{tinting, Attempt, Draw, Effect, FrameRead, Position, Row, ViewId, Views};
use crate::domain::frame::TextPoint;
use crate::domain::jumps::{self, Refusal};

#[cfg(test)]
mod tests;

/// How many wipes of the history a jump not shown yet waits out, from the move
/// of the thumb that asked for it. One more ends it, and the view is shown
/// where it stands: a program that wipes and prints its history faster than
/// it is counted would hold the view's frame back for good.
const RECOUNTS: u64 = 3;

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

/// Where `down` puts a view of `rows` rows over the `held` ones, its thumb
/// grabbed at a share of its way with a row at the view's top, if `grabbed`
/// tells them.
pub(crate) fn land(down: f64, held: u64, rows: u16, grabbed: Option<(f64, u64)>) -> Landing {
    let bottom = bottom(held, rows);
    let index = match grabbed {
        Some((share, top)) => led(down, share, top, bottom),
        None => index(down, bottom),
    };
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

/// The row at `down` of the way when `top` is at `share` of it: evenly from
/// the oldest to `top`, and evenly from there to `bottom`. It never goes back
/// as `down` grows.
fn led(down: f64, share: f64, top: u64, bottom: u64) -> u64 {
    let down = down.clamp(0.0, 1.0);
    let top = top.min(bottom) as f64;
    let row = if down < share {
        top * down / share
    } else if down > share {
        top + (bottom as f64 - top) * (down - share) / (1.0 - share)
    } else {
        top
    };
    row.round() as u64
}

/// The row a view showed at its top as its thumb was grabbed, and the share
/// of the way the thumb was seen at. It holds for one width of the view and
/// one revision of the screen; past them a share is one of all the rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grabbed {
    /// By its first cell; none if the place seen did not tell it.
    top: Option<TextPoint>,
    share: f64,
    cols: u16,
    revision: u64,
}

impl Grabbed {
    /// The thumb at `share` of its way over a view `cols` wide, seen at
    /// `position` at `revision` of the screen.
    pub(super) fn new(position: Position, share: f64, cols: u16, revision: u64) -> Self {
        Self {
            top: position.anchor(),
            share: share.clamp(0.0, 1.0),
            cols,
            revision,
        }
    }

    pub(super) fn share(&self) -> f64 {
        self.share
    }

    pub(super) fn holds(&self, cols: u16, revision: u64) -> bool {
        self.cols == cols && self.revision == revision
    }
}

/// Where the person's thumb takes a view, until the view stands there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Intent {
    /// How far down its way the thumb is, as a share of it.
    down: f64,
    /// What it is dragged from, if that is known.
    grabbed: Option<Grabbed>,
    /// How many times the history had been wiped as the thumb was moved there.
    wipes: u64,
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
    /// Its row cannot be told: the view is to be answered so
    /// ([`Answer::Refused`]).
    Refused,
}

impl Intent {
    /// To the row `down` of all of them, the history wiped `wipes` times by
    /// now.
    pub(super) fn to(down: f64, wipes: u64) -> Self {
        Self {
            down,
            grabbed: None,
            wipes,
            found: None,
        }
    }

    /// The same, to where a thumb `grabbed` so is at `down` of its way.
    pub(super) fn led(down: f64, grabbed: Grabbed, wipes: u64) -> Self {
        Self {
            grabbed: Some(grabbed),
            ..Self::to(down, wipes)
        }
    }

    pub(super) fn down(&self) -> f64 {
        self.down
    }

    /// Whether the history, wiped `wipes` times by now, was wiped more often
    /// since the thumb was moved than it waits out. The ends of the track take
    /// no count, so no wipe ends a jump there.
    pub(super) fn wiped_out(&self, wipes: u64) -> bool {
        Jump::to(self.down) == Jump::Counted && wipes.saturating_sub(self.wipes) > RECOUNTS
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
                        progress: Box::new(Progress::landing(SeekFrom::First, wipes)),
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
    /// There is no place to tell, for this reason: the view is shown where
    /// it stands.
    Refused(Refusal),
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
    /// What it is counted from, while that holds.
    pub grabbed: Option<Grabbed>,
}

impl Wanted {
    /// The row whose index is wanted with the height: a line and a cell of
    /// it.
    pub fn top(&self) -> Option<(LineNo, u32)> {
        let top = self.grabbed?.top?;
        Some((top.line, top.col))
    }
}

impl Row {
    /// Its jump ends with no place told: it is to be drawn where it stands,
    /// owing what it did, and what could not be read for the jump may be
    /// asked for again.
    pub(super) fn give_up_jump(&mut self) {
        self.jump = None;
        if matches!(self.read, FrameRead::Failed { .. }) {
            self.read = FrameRead::Idle;
        }
        self.corners.forgive();
        self.tinting.forgive();
    }
}

impl Views {
    /// What `view` waits for the exact height with, answered already or not:
    /// while it is shown, its thumb is between the ends of its track, and
    /// the screen has a history.
    pub(crate) fn wanted(&self, view: ViewId) -> Option<Wanted> {
        let row = self.rows.get(&view).filter(|_| self.shown(view))?;
        let Intent { down, grabbed, .. } = row.jump?;
        let (cols, revision) = (row.grid.cols, self.geometry.revision);
        let main = !self.buffer.is_some_and(|(alt, _)| alt);
        (main && Jump::to(down) == Jump::Counted).then_some(Wanted {
            view,
            attempt: row.attempt,
            revision,
            cols,
            down,
            grabbed: grabbed.filter(|grabbed| grabbed.holds(cols, revision)),
        })
    }

    /// Where the height just counted, `rows`, puts the view that waits for it
    /// as `wanted`, at the height it has now; none if the row cannot be told.
    pub(crate) fn place(&self, wanted: &Wanted, rows: &ExactRows<'_>) -> Option<Place> {
        let shown = self.rows.get(&wanted.view)?.grid.rows;
        let share = wanted.grabbed.map(|grabbed| grabbed.share);
        match land(wanted.down, rows.rows(), shown, share.zip(rows.top())) {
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
}

/// The exact height's `answer` to `wanted`: a place is kept with the intent,
/// for the same attempt, and the view drawn there — by the screen's change
/// that ends it while an update is held. A refusal, whatever its reason, ends
/// the intent alone and draws the view the same way, where it stands and
/// owing what it did: what was printed while it waited, or the hit that
/// waited with it, is shown. One for a record that could not be read is told
/// at once, held or not ([`Effect::Unreached`]).
pub(super) fn answered(state: &Views, wanted: Wanted, answer: Answer) -> Next<Views, Effect> {
    if state.wanted(wanted.view) != Some(wanted) {
        // Of another share, width, attempt or screen, or of no wait at all.
        return stay();
    }
    let mut next = state.clone();
    let Some(row) = next.rows.get_mut(&wanted.view) else {
        return stay();
    };
    let place = match answer {
        Answer::Placed(place) => place,
        Answer::Refused(refusal) => {
            row.give_up_jump();
            let unreached = match refusal {
                Refusal::Unread => row.unreached(wanted.view),
                Refusal::Untold => None,
            };
            let next = next.drawn([wanted.view]);
            return unreached.into_iter().fold(next, Next::run);
        }
    };
    // The wipes it waits out go on from the same move: a place is not shown
    // yet, and may be lost again.
    row.jump = row.jump.map(|intent| Intent {
        grabbed: wanted.grabbed,
        found: Some(Found {
            revision: wanted.revision,
            place,
            top: None,
        }),
        ..intent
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
