//! Facts used by the views while placing a frame. The row's attempt
//! identifies the target and its FrameRead owns the only read binding.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use keepdeck_vt::{Colors, LineNo, Need, RenderView, ShowError, VtEmulator};

use super::corners::Missing;
use super::jump::{Unplaced, Wanted};
use super::published::Published;
use super::relative::{self, Tail, Walked};
use super::revealing;
use super::{Attempt, Draw, Effect, FrameRead, Position, Row, Seated, Seen, ViewId, Views};
use crate::domain::display::{Drawn, DrawnThumb, FrameSource};
use crate::domain::frame::area::Area;
use crate::domain::frame::shown::{self, Halt, Painted, Shown, Whole};
use crate::domain::frame::{TextPoint, Viewport};
use crate::domain::terminal::Grid;
use crate::domain::under::Moment;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Screen {
    pub alt: bool,
    pub wipes: u64,
    pub pending: bool,
    pub cols: usize,
    pub rows: usize,
}

/// A pending frame can open and close between two attempts. Remember
/// transitions once for the terminal, without visiting every view.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Geometry {
    screen: Option<Screen>,
    pub(super) revision: u64,
    buffer: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Anchor {
    buffer: u64,
    tail: Tail,
}

/// Where a view stands, as far as a pass over the rows in memory tells.
pub(crate) enum Outcome {
    /// Only the indexed seat tells, on the alternate screen: it has no
    /// history to count.
    Absolute,
    Ready(Seated),
    Need { need: Need, progress: Box<Progress> },
    /// The row its jump chose cannot be told: what it waited for is to be
    /// answered so ([`Answer::Refused`](super::jump::Answer::Refused)).
    Refused(Wanted),
}

impl<P: Into<Progress>> From<Walked<P>> for Outcome {
    fn from(walked: Walked<P>) -> Self {
        match walked {
            Walked::Ready(seated) => Self::Ready(seated),
            Walked::Need { need, progress } => Self::Need {
                need,
                progress: Box::new(progress.into()),
            },
        }
    }
}

/// Where the search for a view's place goes on once the record it misses is
/// in memory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    /// For what it owes, or where its thumb takes it.
    Move(relative::Progress),
    /// For the hit it shows, or where it stays, revealed.
    Reveal(revealing::Progress),
}

impl From<relative::Progress> for Progress {
    fn from(progress: relative::Progress) -> Self {
        Self::Move(progress)
    }
}

impl From<revealing::Progress> for Progress {
    fn from(progress: revealing::Progress) -> Self {
        Self::Reveal(progress)
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Walk {
    revision: u64,
    progress: Progress,
}

/// The screen a position was found on, at the width it was read at. A
/// position stands only while the screen still has the same stamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stamp {
    revision: u64,
    width: usize,
    first: LineNo,
    last: Option<Tail>,
}

impl Stamp {
    /// Whether the history's rows from line `oldest` on, read on this
    /// screen, are the same on the one stamped `now`: output below them and
    /// eviction above leave them as they were.
    pub(super) fn keeps(&self, now: &Stamp, oldest: LineNo) -> bool {
        self.revision == now.revision && self.width == now.width && now.first <= oldest
    }
}

/// Where a frame is to stand, and the screen that was decided on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Seat {
    pub seated: Seated,
    pub stamp: Stamp,
}

/// A frame begun for `seat` that misses a record, or waits for a held
/// update to be shown. The rows read so far are shared, as the views' state is cloned at every step.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Gathering {
    seat: Seat,
    at: Arc<Suspended>,
}

impl Gathering {
    /// The text its history rows show, as far as they are read.
    pub(super) fn text(&self, painted: &Painted<'_>) -> Option<Range<TextPoint>> {
        match &*self.at {
            Suspended::Range(_) => None,
            Suspended::Rows(range) => range.text(painted),
        }
    }

    /// Whether a later pass can go on with it on a screen stamped `now`: a
    /// pinned range does while its rows are kept, and one measured from the
    /// newest rows moves with them.
    fn lasts(&self, now: &Stamp) -> bool {
        let then = &self.seat.stamp;
        if then == now {
            return true;
        }
        let oldest = match &*self.at {
            Suspended::Range(progress) => progress.pinned_from(),
            Suspended::Rows(range) => range.pinned_from(),
        };
        oldest.is_some_and(|line| then.keeps(now, line))
    }
}

/// Where its reading stopped. Nothing here borrows the screen.
#[derive(Clone, Debug, PartialEq)]
enum Suspended {
    /// Measuring the range.
    Range(shown::Progress),
    /// Reading the measured range, with the history's rows already there.
    Rows(Shown),
}

/// Why a seated view has no whole frame to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// The target or the screen it was seated on has moved on.
    Stale,
    /// This record of the range is not in memory. The rows read so far wait
    /// for it with the target.
    Need(Need),
    /// The range is whole, and waits so for a corner of the rectangle over
    /// it.
    Corner(Missing),
    /// Its search's hits take this record. Those found so far, and the rows
    /// read so far, wait for it with the target.
    Tints(Need),
    /// The range is whole, and waits to have its search's hits found
    /// ([`Views::tint`]).
    Untinted,
    /// Rows of the range are gone, or no longer follow one another.
    Lost,
}

impl From<Halt> for Miss {
    fn from(halt: Halt) -> Self {
        match halt {
            Halt::Need(need) => Self::Need(need),
            Halt::Short | Halt::Lost => Self::Lost,
        }
    }
}

impl From<ShowError> for Miss {
    fn from(error: ShowError) -> Self {
        match error {
            ShowError::Empty | ShowError::Lost | ShowError::Discontinuous => Self::Lost,
        }
    }
}

impl Geometry {
    /// How many times the history had been wiped as the screen was last
    /// observed.
    pub(super) fn wipes(&self) -> u64 {
        self.screen.map_or(0, |screen| screen.wipes)
    }

    pub(super) fn walk(&self, progress: Progress) -> Walk {
        Walk {
            revision: self.revision,
            progress,
        }
    }

    pub(super) fn resume(&self, walk: &Walk) -> Option<Progress> {
        (self.revision == walk.revision).then_some(walk.progress)
    }
}

impl Views {
    /// The last row `old` started moving from, for the same view that moves on
    /// before it is seated: none once the buffer or the history is another.
    pub(super) fn kept_tail(&self, old: &Row) -> Option<Anchor> {
        let wipes = self.geometry.screen?.wipes;
        old.tail
            .filter(|anchor| anchor.buffer == self.geometry.buffer && anchor.tail.wipes == wipes)
    }

    /// Keep the walk across turns of one unseated scroll. A reversal still
    /// starts a fresh walk even when the accumulated debt has not yet changed
    /// direction. The caller has already ruled out changed metrics, and a
    /// `row` that does not move on from where `old` stood.
    pub(super) fn continue_wheel(
        &self,
        view: ViewId,
        old: &Row,
        row: &mut Row,
        up: bool,
    ) -> Option<Effect> {
        if old.wheel_up != Some(up) || (row.position == Position::Follow && row.tail.is_none()) {
            return None;
        }
        let (walk, need) = match &old.read {
            FrameRead::Waiting {
                walk: Some(walk),
                need,
                ..
            } => (walk, Some(*need)),
            FrameRead::Continuing(walk) => (walk, None),
            _ => return None,
        };
        let Progress::Move(progress) = self.geometry.resume(walk)? else {
            return None;
        };
        let progress = progress.retarget(
            &self.seat_draw(view, row),
            row.tail.map(|anchor| anchor.tail),
        )?;
        row.read = FrameRead::Continuing(Arc::new(self.geometry.walk(progress.into())));
        // A normal Draw can check the cursor immediately and register the
        // record it actually needs before cancellation. While held only
        // an unchanged outstanding cursor can be rebound without a draw.
        if !self.held || !progress.awaits_record() {
            return None;
        }
        Some(Effect::ContinueRead {
            view,
            attempt: row.attempt,
            need: need?,
            progress: progress.into(),
        })
    }

    /// Record a VT observation in place. These facts affect neither timers
    /// nor other view effects and never require cloning the views.
    pub(crate) fn observe(&mut self, screen: Screen) {
        let geometry = &mut self.geometry;
        if geometry.screen != Some(screen) {
            if geometry.screen.is_some_and(|old| old.alt != screen.alt) {
                geometry.buffer += 1;
            }
            geometry.revision += 1;
            geometry.screen = Some(screen);
        }
    }

    /// Whether a frame made from `source` tells where `view`'s text is: it is
    /// of the buffer shown now, at the cell and the size the view has. What
    /// its rows read may have changed since.
    pub(crate) fn fits(&self, view: ViewId, source: &FrameSource) -> bool {
        let grid = Grid {
            cols: source.cols,
            rows: source.rows,
        };
        self.metrics.is_some()
            && source.metrics == self.metrics
            && source.buffer == self.geometry.buffer
            && self.rows.get(&view).is_some_and(|row| row.grid == grid)
    }

    /// What `view` shows on screen, as `drawn` tells it: none once it is of
    /// another screen than the one last observed, of other cells than the
    /// view has now, or its top row is above `first`, the first line held —
    /// eviction alone leaves the revision as it was.
    pub(crate) fn seen(&self, view: ViewId, drawn: DrawnThumb, first: LineNo) -> Option<Seen> {
        let row = self.rows.get(&view)?;
        let screen = self.geometry.screen?;
        let metrics = self.metrics?;
        let source = drawn.source;
        let stands = source.revision == self.geometry.revision
            && self.fits(view, &source)
            && drawn.rows == row.grid.rows
            && first <= drawn.top.line;
        stands.then(|| Seen {
            thumb: drawn.thumb,
            position: Position::Pinned {
                top: drawn.top,
                cell: Some(drawn.start),
                into: f64::from(drawn.offset_px) / metrics.scale,
                wipes: screen.wipes,
                revealed: false,
            },
        })
    }

    /// `published` is on screen in `view` from now on.
    pub(crate) fn publish(&mut self, view: ViewId, published: Published) {
        if let Some(row) = self.rows.get_mut(&view) {
            row.published = Some(Arc::new(published));
        }
    }

    /// The frame on screen in `view`, while its history rows read the same,
    /// in these `colors`, on the screen of `stamp`.
    pub(crate) fn published(
        &self,
        view: ViewId,
        stamp: &Stamp,
        colors: &Colors,
    ) -> Option<Arc<Published>> {
        let published = self.rows.get(&view)?.published.as_ref()?;
        published
            .stands(stamp, colors)
            .then(|| Arc::clone(published))
    }

    /// What the frame last shown in `view` shows at `at`, drawn yet or not;
    /// none once its history rows read otherwise.
    pub(crate) fn latest(&self, view: ViewId, at: Duration) -> Option<Drawn> {
        let published = self.rows.get(&view)?.published.as_ref()?;
        Some(published.shown_at(at))
    }

    /// The buffer of the screen last observed ([`FrameSource::buffer`]).
    pub(crate) fn buffer(&self) -> u64 {
        self.geometry.buffer
    }

    /// The size of the screen last observed: each resize of it is.
    pub(super) fn screen_size(&self) -> Option<Grid> {
        let cells = |count: usize| u16::try_from(count).unwrap_or(u16::MAX);
        self.geometry.screen.map(|screen| Grid {
            cols: cells(screen.cols),
            rows: cells(screen.rows),
        })
    }

    /// The revision of the screen last observed.
    pub(crate) fn revision(&self) -> u64 {
        self.geometry.revision
    }

    /// The screen last observed, as a reading of its text goes by it.
    pub(crate) fn moment(&self) -> Moment {
        Moment {
            buffer: self.geometry.buffer,
            revision: self.geometry.revision,
        }
    }

    /// `view` moves from the last row of `screen`, or from the one it began
    /// at. One that comes down to the bottom from there is at the bottom, and
    /// owes nothing for the way past it.
    pub(crate) fn anchored(&mut self, view: ViewId, attempt: Attempt, screen: &VtEmulator) {
        let row_pt = self.metrics.and_then(|metrics| metrics.row_pt());
        let row = self.rows.get_mut(&view);
        let Some(row) = row.filter(|row| row.attempt == attempt) else {
            return;
        };
        let Some(began) = row.tail else {
            row.tail = Tail::at(&screen.view(), screen.wipes()).map(|tail| Anchor {
                buffer: self.geometry.buffer,
                tail,
            });
            return;
        };
        let seen = screen.view_for_step(usize::from(row.grid.cols));
        if began.tail.meets_bottom(&seen, row.owed, row_pt) {
            row.tail = None;
            row.owed = 0.0;
        }
    }

    fn tail(&self, draw: &Draw) -> Option<Tail> {
        let row = self.rows.get(&draw.view)?;
        let anchor = row.tail?;
        (row.attempt == draw.attempt && anchor.buffer == self.geometry.buffer)
            .then_some(anchor.tail)
    }

    /// Where `draw`'s view stands, or the record missing to tell. A frame
    /// already begun keeps its seat, taken over to the screen of `stamp`:
    /// seating it anew could ask again for records it no longer needs. Only
    /// a successful Seated spends the movement owed by this attempt. A jump
    /// seats its view where it takes it once that is known; until its height
    /// is counted the frame on screen stays. A search's hit is placed from
    /// where all that takes the view. The alternate screen has no history to
    /// count, and the indexed seat serves it.
    pub(crate) fn seat_frame(
        &mut self,
        screen: &RenderView<'_>,
        draw: &Draw,
        stamp: Stamp,
        wipes: u64,
    ) -> Option<Outcome> {
        let tail = self.tail(draw);
        let alt = self.geometry.screen.is_some_and(|screen| screen.alt);
        let revision = self.geometry.revision;
        let row = self.rows.get_mut(&draw.view)?;
        // Let go even by a draw that shows nothing in its place.
        row.published = row
            .published
            .take()
            .filter(|published| published.stands(&stamp, screen.colors()));
        if row.attempt != draw.attempt || row.read.waiting().is_some() {
            return None;
        }
        // A frame begun at a row of the live screen is of that row only
        // until output comes: where the jump takes it is asked anew. One
        // begun for a hit stays there.
        let shifts = draw.reveal.is_none() && row.jump.is_some_and(|intent| intent.shifts());
        row.gathering = row
            .gathering
            .take()
            .filter(|begun| begun.lasts(&stamp) && (!shifts || begun.seat.stamp == stamp));
        if let Some(begun) = &mut row.gathering {
            begun.seat.stamp = stamp;
            let was = begun.seat.seated;
            // Let go of at a speed since, it stands at the same row, but shows
            // the rows on its way too: they are measured anew.
            let seated = draw.seated(was.position);
            if seated != was {
                row.gathering = None;
            }
            return Some(Outcome::Ready(seated));
        }
        let (moved, revealed) = match &row.read {
            FrameRead::Continuing(walk)
            | FrameRead::Loaded {
                walk: Some(walk), ..
            } => match self.geometry.resume(walk) {
                Some(Progress::Move(progress)) => (Some(progress), None),
                Some(Progress::Reveal(progress)) => (None, Some(progress)),
                None => (None, None),
            },
            _ => (None, None),
        };
        if let Some(intent) = row.jump.as_mut().filter(|_| draw.reveal.is_none()) {
            match intent.seat(screen, draw, wipes, revision, moved) {
                Ok(walked) => return Some(walked.into()),
                Err(Unplaced::Unanswered) if alt => {}
                Err(Unplaced::Unanswered) => return None,
                Err(Unplaced::Refused) => return self.wanted(draw.view).map(Outcome::Refused),
            }
        }
        let reveals = draw.reveal.is_some() || draw.stays_revealed();
        if alt && (reveals || draw.jump.is_some()) {
            return Some(Outcome::Absolute);
        }
        // The frame on screen spares reading the record of its top row again.
        let shown = row.published.as_deref();
        let at_hand = draw
            .position
            .anchor()
            .and_then(|point| shown?.row_holding(point));
        if !reveals {
            let walked = relative::seat(screen, draw, wipes, tail, moved, at_hand);
            return Some(walked.into());
        }
        let jump = &mut row.jump;
        let mut refused = false;
        let stand = |progress: Option<relative::Progress>| {
            let landed = jump
                .as_mut()
                .map(|intent| intent.seat(screen, draw, wipes, revision, progress));
            let progress = match landed {
                Some(Ok(walked)) => return Some(walked),
                Some(Err(Unplaced::Unanswered)) => return None,
                Some(Err(Unplaced::Refused)) => {
                    refused = true;
                    return None;
                }
                None => progress,
            };
            Some(relative::stand(screen, draw, wipes, tail, progress, at_hand))
        };
        let walked = revealing::seat(screen, draw, wipes, shown, revealed, stand);
        if refused {
            return self.wanted(draw.view).map(Outcome::Refused);
        }
        walked.map(Outcome::from)
    }

    pub(crate) fn stamp(&self, screen: &RenderView<'_>, wipes: u64) -> Stamp {
        Stamp {
            revision: self.geometry.revision,
            width: screen.width(),
            first: screen.first(),
            last: Tail::at(screen, wipes),
        }
    }

    /// The rows `seat` shows, once all of them are there, then what `draw`'s
    /// rectangle covers ([`Views::area`]). A record missing for either
    /// suspends the reading with the target, and so do its search's hits not
    /// found yet on the history's rows; the next call for the same seat goes
    /// on from there, without the rows already read. The history's rows
    /// `painted` has are not read at all.
    pub(crate) fn gather<'a>(
        &mut self,
        screen: &RenderView<'a>,
        draw: &Draw,
        seat: &Seat,
        wipes: u64,
        painted: &Painted<'a>,
    ) -> Result<(Whole<'a>, Option<Area>), Miss> {
        let mut range = self.range(screen, draw, seat, wipes)?;
        let whole = loop {
            match range.read(screen, painted) {
                Ok(whole) => break whole,
                Err(Halt::Need(need)) => {
                    self.suspend(draw.view, seat, Suspended::Rows(range));
                    return Err(Miss::Need(need));
                }
                // It shows the newest rows, pressed to the bottom, where
                // no range is short.
                Err(Halt::Short) => {
                    let bottom = shown::start(screen, Viewport::Bottom, usize::from(draw.rows));
                    range = self.measured(draw.view, seat, bottom)?;
                }
                Err(Halt::Lost) => return Err(Miss::Lost),
            }
        };
        match self.area(draw, screen, &seat.stamp, &whole.rows) {
            Ok(_) if !self.tinted(draw, whole.text(), &seat.stamp) => {
                self.suspend(draw.view, seat, Suspended::Rows(whole.into_range()));
                Err(Miss::Untinted)
            }
            Ok(area) => Ok((whole, area)),
            Err(missing) => {
                self.suspend(draw.view, seat, Suspended::Rows(whole.into_range()));
                Err(Miss::Corner(missing))
            }
        }
    }

    /// Take the history's part of what `seat` shows, find the corners of
    /// `draw`'s rectangle and suspend there: the live screen is read once it
    /// may be shown, and the rows `painted` has are taken from it then.
    pub(crate) fn hold(
        &mut self,
        screen: &RenderView<'_>,
        draw: &Draw,
        seat: &Seat,
        wipes: u64,
        painted: &Painted<'_>,
    ) -> Result<(), Miss> {
        let mut range = self.range(screen, draw, seat, wipes)?;
        let held = match range.stock(screen, painted) {
            Ok(live) => self
                .area(draw, screen, &seat.stamp, &range.rows(painted, live))
                .map(|_| ())
                .map_err(Miss::Corner),
            Err(Halt::Need(need)) => Err(Miss::Need(need)),
            Err(Halt::Short | Halt::Lost) => return Err(Miss::Lost),
        };
        self.suspend(draw.view, seat, Suspended::Rows(range));
        held
    }

    /// The range of `seat` as far as it is read, once it is measured, while
    /// its target and its screen are still the ones it was found for.
    fn range(
        &mut self,
        screen: &RenderView<'_>,
        draw: &Draw,
        seat: &Seat,
        wipes: u64,
    ) -> Result<Shown, Miss> {
        let stamp = self.stamp(screen, wipes);
        let row = self
            .rows
            .get_mut(&draw.view)
            .filter(|row| row.attempt == seat.seated.attempt && row.read.waiting().is_none())
            .ok_or(Miss::Stale)?;
        // Whatever this pass comes to, what was suspended before is spent.
        let gathering = row.gathering.take();
        if screen.width() != usize::from(draw.cols).max(1) || seat.stamp != stamp {
            return Err(Miss::Stale);
        }
        // Seating has settled whether the frame begun still holds. Within
        // a pass it must be for this very seat, on this very screen.
        let outcome = match gathering.filter(|gathering| gathering.seat == *seat) {
            Some(gathering) => match Arc::unwrap_or_clone(gathering.at) {
                Suspended::Range(progress) => progress.resume(screen),
                Suspended::Rows(range) => return Ok(range),
            },
            None => shown::start(screen, seat.seated.viewport, usize::from(draw.rows)),
        };
        self.measured(draw.view, seat, outcome)
    }

    fn measured(
        &mut self,
        view: ViewId,
        seat: &Seat,
        outcome: shown::Outcome,
    ) -> Result<Shown, Miss> {
        match outcome {
            shown::Outcome::Ready(range) => Ok(range),
            shown::Outcome::Need { need, progress } => {
                self.suspend(view, seat, Suspended::Range(progress));
                Err(Miss::Need(need))
            }
            shown::Outcome::Lost => Err(Miss::Lost),
        }
    }

    fn suspend(&mut self, view: ViewId, seat: &Seat, at: Suspended) {
        if let Some(row) = self.rows.get_mut(&view) {
            row.gathering = Some(Gathering {
                seat: *seat,
                at: Arc::new(at),
            });
        }
    }

    /// Whether to seat a missed frame again, from its anchor. Only lost
    /// rows are worth it, and only once for a target. Otherwise the frame
    /// on screen stays.
    pub(crate) fn reseat(&mut self, view: ViewId, attempt: Attempt, miss: Miss) -> bool {
        if miss != Miss::Lost {
            return false;
        }
        let Some(row) = self
            .rows
            .get_mut(&view)
            .filter(|row| row.attempt == attempt && !row.reseated)
        else {
            return false;
        };
        row.reseated = true;
        match &mut row.read {
            FrameRead::Continuing(_) => row.read = FrameRead::Idle,
            FrameRead::Loaded { walk, .. } => *walk = None,
            FrameRead::Idle | FrameRead::Waiting { .. } | FrameRead::Failed { .. } => {}
        }
        true
    }
}
