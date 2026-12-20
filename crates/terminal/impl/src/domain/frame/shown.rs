//! The rows covered by a seated viewport, measured from its own top.
//! Only the scrollbar needs to know where they stand in the history.

use std::borrow::Cow;
use std::time::Duration;

use keepdeck_vt::{
    DisplayRow, DisplayStop, LineNo, Need, RenderView, Row, RowId, ScrollExtent, Seek, SeekFrom,
    SeekResult,
};

use super::{FrameGlide, Viewport};
use crate::domain::scroll::{offset_at, Segment};

/// A glide measured in pixels from the first row of the batch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glide {
    pub segment: Segment,
    pub stop: Duration,
    pub rows: usize,
    pub row_px: f64,
}

impl Glide {
    /// The Frame's glide, its first row standing at `extent`.
    pub(super) fn standing(self, extent: ScrollExtent) -> FrameGlide {
        FrameGlide {
            segment: self.segment,
            stop: self.stop,
            rows: self.rows,
            row_px: self.row_px,
            extent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub offset_px: f32,
    pub glide: Option<Glide>,
    /// It shows the newest rows, whichever they are.
    pub bottom: bool,
}

/// The unclipped distances to either end of the motion. The lower part
/// includes the seated top and the height of the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plan {
    pub(super) top: Option<RowId>,
    pub(super) rows: usize,
    pub(super) above: usize,
    pub(super) from_top: usize,
    offset_px: f32,
    glide: Option<Glide>,
}

impl Plan {
    pub(super) fn of(viewport: Viewport, rows: usize) -> Self {
        let rows = rows.max(1);
        let (top, offset_px, glide) = match viewport {
            Viewport::Bottom => (None, 0.0, None),
            Viewport::At { top, offset_px } => (Some(top), offset_px, None),
            Viewport::Glide {
                top,
                offset_px,
                segment,
                stop,
                row_px,
            } => (
                Some(top),
                offset_px,
                (row_px > 0.0 && row_px.is_finite()).then_some(Glide {
                    segment,
                    stop,
                    rows,
                    row_px,
                }),
            ),
        };
        let offset_px = if offset_px > 0.0 && offset_px.is_finite() {
            offset_px
        } else {
            0.0
        };
        let (above, below) = match glide {
            None => (0, usize::from(offset_px > 0.0)),
            Some(glide) => {
                let offset = f64::from(offset_px);
                let travel = offset_at(&glide.segment, glide.stop) - glide.segment.o0;
                let travel = if travel.is_finite() { travel } else { 0.0 };
                let low = offset + travel.min(0.0);
                let high = offset + travel.max(0.0);
                (
                    (-low.min(0.0) / glide.row_px).ceil() as usize,
                    (high / glide.row_px).ceil() as usize,
                )
            }
        };
        Self {
            top,
            rows,
            above,
            from_top: rows.saturating_add(below),
            offset_px,
            glide,
        }
    }

    /// Only rows actually reached above the anchor contribute to o0.
    pub(super) fn place(self, above: usize, count: usize) -> Placement {
        let glide = self.glide.map(|mut glide| {
            glide.segment.o0 = above as f64 * glide.row_px + f64::from(self.offset_px);
            glide
        });
        let offset_px = if glide.is_none() && count > self.rows {
            self.offset_px
        } else {
            0.0
        };
        Placement {
            offset_px,
            glide,
            bottom: self.top.is_none(),
        }
    }
}

/// A display row of the history, owned so that it outlives the record it
/// was read from. The live ring's rows never wait for a read.
#[derive(Clone, Debug, PartialEq)]
struct StoredRow {
    id: RowId,
    start: u32,
    row: Row,
}

impl From<DisplayRow<'_>> for StoredRow {
    fn from(row: DisplayRow<'_>) -> Self {
        Self {
            id: row.id,
            start: row.start,
            row: row.row.into_owned(),
        }
    }
}

impl From<StoredRow> for DisplayRow<'_> {
    fn from(row: StoredRow) -> Self {
        Self {
            id: row.id,
            start: row.start,
            row: Cow::Owned(row.row),
        }
    }
}

/// The range a viewport shows, measured: at most `limit` rows from `first`
/// on, `above` of them over its top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Measured {
    plan: Plan,
    first: RowId,
    above: usize,
    limit: usize,
}

impl Measured {
    /// The line its first row is of.
    pub(crate) fn oldest(&self) -> LineNo {
        self.first.line
    }
}

/// A measured range and how far it is read: the history's rows already
/// there, then at most `remaining` more from `next`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    measured: Measured,
    rows: Vec<StoredRow>,
    next: RowId,
    remaining: usize,
}

/// Every row of a frame, and how they stand in it.
#[derive(Debug)]
pub(crate) struct Whole<'a> {
    pub rows: Vec<DisplayRow<'a>>,
    /// How many of the first rows are the history's: the live screen's come
    /// after them.
    pub history: usize,
    pub measured: Measured,
    pub placement: Placement,
}

/// Why a range is not whole. It stays where its reading stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Halt {
    Need(Need),
    /// Less than a view of rows is held below the seated top. A short
    /// history shown from its bottom is whole instead.
    Short,
    Lost,
}

impl Shown {
    /// The oldest line this range needs, the rows already read included.
    /// None when the newest rows set either end of it: it has no top of its
    /// own, or the history ended before the motion did.
    pub(crate) fn pinned_from(&self) -> Option<LineNo> {
        let Measured {
            plan, above, limit, ..
        } = self.measured;
        (plan.top.is_some() && limit >= above.saturating_add(plan.from_top))
            .then(|| self.measured.oldest())
    }

    /// Take over the history's rows from where the range stopped, and
    /// answer with the live screen's rows after them. Those change under
    /// the range and are read again each time.
    pub(crate) fn stock<'a>(
        &mut self,
        screen: &RenderView<'a>,
    ) -> Result<Vec<DisplayRow<'a>>, Halt> {
        if self.remaining == 0 {
            return Ok(Vec::new());
        }
        let mut display = screen.display_rows(self.next, self.remaining);
        // VT can clamp a shortened line's sub-row: the batch must start at
        // the very row asked for.
        match (display.rows.first(), display.stop) {
            (Some(row), _) if row.id == self.next => {}
            (None, DisplayStop::Need { .. }) => {}
            _ => return Err(Halt::Lost),
        }
        let live = display.rows.split_off(display.history_rows);
        self.remaining -= display.rows.len();
        self.rows.extend(display.rows.into_iter().map(StoredRow::from));
        match (live.first(), display.stop) {
            (Some(row), _) => self.next = row.id,
            (None, DisplayStop::Need { next, .. } | DisplayStop::Limit { next }) => {
                self.next = next;
            }
            (None, DisplayStop::End | DisplayStop::Lost) => {}
        }
        match display.stop {
            DisplayStop::Need { need, .. } => Err(Halt::Need(need)),
            DisplayStop::Lost => Err(Halt::Lost),
            DisplayStop::End | DisplayStop::Limit { .. } => Ok(live),
        }
    }

    /// Read the range to its end, handing over its rows. A partial read
    /// cannot decide whether a fractional offset fits, so only a whole one
    /// is placed.
    pub(crate) fn read<'a>(&mut self, screen: &RenderView<'a>) -> Result<Whole<'a>, Halt> {
        let live = self.stock(screen)?;
        let history = self.rows.len();
        let Measured { plan, above, .. } = self.measured;
        let rows: Vec<_> = std::mem::take(&mut self.rows)
            .into_iter()
            .map(DisplayRow::from)
            .chain(live)
            .collect();
        if let Some(top) = plan.top {
            if rows.get(above).map(|row| row.id) != Some(top) {
                return Err(Halt::Lost);
            }
            if rows.len() - above < plan.rows {
                return Err(Halt::Short);
            }
        }
        let placement = plan.place(above, rows.len());
        Ok(Whole {
            rows,
            history,
            measured: self.measured,
            placement,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outcome {
    Ready(Shown),
    Need { need: Need, progress: Progress },
    /// The caller must seat the view again.
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Progress {
    plan: Plan,
    phase: Phase,
    width: usize,
    seek: Seek,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Bottom,
    Anchor(RowId),
    Up(RowId),
    Down { first: RowId, above: usize },
}

/// Find the display range without counting the history. At needs no
/// end probe, as the display read itself will clip the extra row.
pub(crate) fn start(screen: &RenderView<'_>, viewport: Viewport, rows: usize) -> Outcome {
    let plan = Plan::of(viewport, rows);
    let (phase, step) = match plan.top {
        None => (Phase::Bottom, screen.step(SeekFrom::Last, up(plan.rows - 1))),
        Some(top) => (Phase::Anchor(top), screen.step(SeekFrom::Row(top), 0)),
    };
    advance(screen, plan, phase, step)
}

impl Progress {
    /// The oldest line known to be needed; none when measuring from the
    /// newest rows. A walk above the top reports a lost cursor by itself.
    pub(crate) fn pinned_from(&self) -> Option<LineNo> {
        match self.phase {
            Phase::Bottom => None,
            Phase::Anchor(top) | Phase::Up(top) => Some(top.line),
            Phase::Down { first, .. } => Some(first.line),
        }
    }

    pub(crate) fn resume(self, screen: &RenderView<'_>) -> Outcome {
        if screen.width() != self.width
            || matches!(self.phase, Phase::Down { first, .. } if first.line < screen.first())
        {
            return Outcome::Lost;
        }
        advance(screen, self.plan, self.phase, screen.resume_step(self.seek))
    }
}

fn up(rows: usize) -> i64 {
    i64::try_from(rows).map_or(i64::MIN, |rows| -rows)
}

fn advance(
    screen: &RenderView<'_>,
    plan: Plan,
    mut phase: Phase,
    mut step: SeekResult,
) -> Outcome {
    loop {
        let (position, distance) = match step {
            SeekResult::Lost | SeekResult::Empty => return Outcome::Lost,
            SeekResult::Need { need, resume } => {
                return Outcome::Need {
                    need,
                    progress: Progress {
                        plan,
                        phase,
                        width: screen.width(),
                        seek: resume,
                    },
                };
            }
            SeekResult::Reached {
                position, moved, ..
            } => (
                position,
                usize::try_from(moved.unsigned_abs()).unwrap_or(usize::MAX),
            ),
        };
        let ready = |first, above, limit| {
            Outcome::Ready(Shown {
                measured: Measured {
                    plan,
                    first,
                    above,
                    limit,
                },
                rows: Vec::new(),
                next: first,
                remaining: limit,
            })
        };
        let (top, first, above) = match phase {
            Phase::Bottom => return ready(position, 0, distance.saturating_add(1)),
            Phase::Anchor(top) => {
                if position != top {
                    return Outcome::Lost;
                }
                if plan.glide.is_none() {
                    return ready(top, 0, plan.from_top);
                }
                if plan.above != 0 {
                    phase = Phase::Up(top);
                    step = screen.step(SeekFrom::Row(top), up(plan.above));
                    continue;
                }
                (top, top, 0)
            }
            Phase::Up(top) => (top, position, distance),
            Phase::Down { first, above } => {
                let limit = above.saturating_add(distance).saturating_add(1);
                return ready(first, above, limit);
            }
        };
        // Measure the lower end from the seated top. A miss here must not
        // retrace the upper part, which may have left the read cache.
        phase = Phase::Down { first, above };
        let down = i64::try_from(plan.from_top - 1).unwrap_or(i64::MAX);
        step = screen.step(SeekFrom::Row(top), down);
    }
}
