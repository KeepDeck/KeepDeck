//! The rows covered by a seated viewport, measured from its own top.
//! Only the scrollbar needs to know where they stand in the history.

use std::borrow::Cow;
use std::ops::Range;
use std::time::Duration;

use keepdeck_vt::{
    DisplayRow, DisplayStop, LineNo, Need, RenderView, Row, RowId, ScrollExtent, Seek, SeekFrom,
    SeekResult,
};

use super::{CellWidth, FrameGlide, FrameRow, RowPrint, TextPoint, Viewport};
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
    end: Option<u32>,
    row: Row,
}

impl From<DisplayRow<'_>> for StoredRow {
    fn from(row: DisplayRow<'_>) -> Self {
        Self {
            id: row.id,
            start: row.start,
            end: row.end,
            row: row.row.into_owned(),
        }
    }
}

impl StoredRow {
    fn display(&self) -> DisplayRow<'_> {
        DisplayRow {
            id: self.id,
            start: self.start,
            end: self.end,
            row: Cow::Borrowed(&self.row),
        }
    }
}

impl From<StoredRow> for DisplayRow<'_> {
    fn from(row: StoredRow) -> Self {
        Self {
            id: row.id,
            start: row.start,
            end: row.end,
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

/// The frame on screen, to take rows from: the first `history` of its rows
/// are the history's, and their cells are still drawn the same. None of it
/// is taken where there is no such frame.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Painted<'a> {
    pub rows: &'a [FrameRow],
    pub history: usize,
}

impl<'a> Painted<'a> {
    /// Its rows that `measured` begins with, found by the first one's id:
    /// the same row may stand elsewhere in the two.
    fn leading(&self, measured: &Measured) -> Range<usize> {
        let history = &self.rows[..self.history];
        let Ok(at) = history.binary_search_by_key(&measured.first, |row| row.id) else {
            return 0..0;
        };
        let end = self.history.min(at.saturating_add(measured.limit));
        // With no row after it here, the last one is read again: only the
        // screen can tell which comes next.
        let untold = end == self.rows.len() && end - at < measured.limit;
        at..end - usize::from(untold)
    }

    fn sources(&self, rows: Range<usize>) -> impl Iterator<Item = RowSource<'a>> {
        self.rows[rows].iter().map(RowSource::Painted)
    }
}

/// Where a frame's row comes from.
#[derive(Debug)]
pub(crate) enum RowSource<'a> {
    Read(DisplayRow<'a>),
    /// A row of the history, its cells as the frame on screen has them.
    Painted(&'a FrameRow),
}

impl RowSource<'_> {
    pub(crate) fn id(&self) -> RowId {
        match self {
            Self::Read(read) => read.id,
            Self::Painted(row) => row.id,
        }
    }

    pub(super) fn start(&self) -> u32 {
        match self {
            Self::Read(read) => read.start,
            Self::Painted(row) => row.start,
        }
    }

    pub(super) fn end(&self) -> Option<u32> {
        match self {
            Self::Read(read) => read.end,
            Self::Painted(row) => row.end,
        }
    }

    pub(super) fn continues(&self) -> bool {
        match self {
            Self::Read(read) => read.row.wrapped(),
            Self::Painted(row) => row.continues,
        }
    }

    pub(super) fn print(&self) -> RowPrint {
        match self {
            Self::Read(read) => RowPrint::of(&read.row),
            Self::Painted(row) => row.print,
        }
    }

    pub(super) fn cols(&self) -> usize {
        match self {
            Self::Read(read) => read.row.cells().len(),
            Self::Painted(row) => row.cells.len(),
        }
    }

    /// Whether a wide character starts at `col`; none past its cells.
    pub(super) fn wide(&self, col: usize) -> Option<bool> {
        match self {
            Self::Read(read) => Some(read.row.cells().get(col)?.flags().wide_char()),
            Self::Painted(row) => Some(row.cells.get(col)?.width == CellWidth::Wide),
        }
    }
}

/// The text the history's rows from `first` to `last` show: to the start of
/// the next line when `last` ends its own.
fn text_between(first: &RowSource<'_>, last: &RowSource<'_>) -> Range<TextPoint> {
    let start = TextPoint {
        line: first.id().line,
        col: first.start(),
    };
    let line = last.id().line;
    let end = match last.end() {
        Some(col) => TextPoint { line, col },
        None => TextPoint {
            line: LineNo(line.0.saturating_add(1)),
            col: 0,
        },
    };
    start..end
}

/// A measured range and how far it is read: the first `painted` rows are
/// left to the frame on screen, the history's after them are already
/// there, then at most `remaining` more from `next`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    measured: Measured,
    painted: usize,
    rows: Vec<StoredRow>,
    next: RowId,
    remaining: usize,
}

/// Every row of a frame, and how they stand in it.
#[derive(Debug)]
pub(crate) struct Whole<'a> {
    pub rows: Vec<RowSource<'a>>,
    /// How many of the first rows the frame on screen gave.
    painted: usize,
    /// How many of the first rows are the history's: the live screen's come
    /// after them.
    pub history: usize,
    pub measured: Measured,
    pub placement: Placement,
}

impl Whole<'_> {
    /// The text its history rows show; none without any.
    pub(crate) fn text(&self) -> Option<Range<TextPoint>> {
        let rows = &self.rows[..self.history];
        Some(text_between(rows.first()?, rows.last()?))
    }

    /// The range again, as far as it stays read: the history's rows are
    /// kept, and the live screen's are read anew.
    pub(crate) fn into_range(self) -> Shown {
        let Self {
            mut rows,
            painted,
            history,
            measured,
            ..
        } = self;
        let next = rows.get(history).map_or(measured.first, RowSource::id);
        rows.truncate(history);
        let read = rows.into_iter().filter_map(|row| match row {
            RowSource::Read(read) => Some(StoredRow::from(read)),
            RowSource::Painted(_) => None,
        });
        Shown {
            measured,
            painted,
            rows: read.collect(),
            next,
            remaining: measured.limit - history,
        }
    }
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

    /// None of `measured` read yet.
    pub(crate) fn of(measured: Measured) -> Self {
        Self {
            measured,
            painted: 0,
            rows: Vec::new(),
            next: measured.first,
            remaining: measured.limit,
        }
    }

    /// Leave to `painted` the rows it begins with, and answer with which of
    /// its they are. A range already begun goes on with as many as it left
    /// then, though the frame may have more by now; one whose frame no
    /// longer has them is read from its start.
    fn lean(&mut self, painted: &Painted<'_>) -> Range<usize> {
        let Measured { first, limit, .. } = self.measured;
        let leading = painted.leading(&self.measured);
        let begun = self.painted > 0 || !self.rows.is_empty();
        if !begun || leading.len() < self.painted {
            self.painted = leading.len();
            self.rows.clear();
            self.next = match painted.rows.get(leading.end) {
                Some(row) if !leading.is_empty() => row.id,
                _ => first,
            };
            self.remaining = limit - leading.len();
        }
        leading.start..leading.start + self.painted
    }

    /// Take over the history's rows from where the range stopped, but for
    /// those `painted` has, and answer with the live screen's rows after
    /// them. Those change under the range and are read again each time.
    pub(crate) fn stock<'a>(
        &mut self,
        screen: &RenderView<'a>,
        painted: &Painted<'_>,
    ) -> Result<Vec<DisplayRow<'a>>, Halt> {
        self.lean(painted);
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

    /// The text the history's rows it has by now show, those left to
    /// `painted` among them; none without any.
    pub(crate) fn text(&self, painted: &Painted<'_>) -> Option<Range<TextPoint>> {
        let from = painted.leading(&self.measured).start;
        let leading = &painted.rows[from..from + self.painted];
        let mut read = self.rows.iter().map(StoredRow::display).map(RowSource::Read);
        let last = read.next_back();
        let first = leading
            .first()
            .map(RowSource::Painted)
            .or_else(|| self.rows.first().map(|row| RowSource::Read(row.display())))?;
        let last = last.or_else(|| leading.last().map(RowSource::Painted))?;
        Some(text_between(&first, &last))
    }

    /// The rows it has once [`stock`](Self::stock) answered with `live`,
    /// those left to `painted` among them.
    pub(crate) fn rows<'r>(
        &'r self,
        painted: &Painted<'r>,
        live: Vec<DisplayRow<'r>>,
    ) -> Vec<RowSource<'r>> {
        let from = painted.leading(&self.measured).start;
        let read = self.rows.iter().map(StoredRow::display).chain(live);
        painted
            .sources(from..from + self.painted)
            .chain(read.map(RowSource::Read))
            .collect()
    }

    /// Read the range to its end, handing over its rows, those `painted`
    /// has among them. A partial read cannot decide whether a fractional
    /// offset fits, so only a whole one is placed.
    pub(crate) fn read<'a>(
        &mut self,
        screen: &RenderView<'a>,
        painted: &Painted<'a>,
    ) -> Result<Whole<'a>, Halt> {
        let live = self.stock(screen, painted)?;
        let leading = self.lean(painted);
        let history = self.painted + self.rows.len();
        let Measured { plan, above, .. } = self.measured;
        let read = std::mem::take(&mut self.rows)
            .into_iter()
            .map(DisplayRow::from)
            .chain(live);
        let rows: Vec<_> = painted
            .sources(leading)
            .chain(read.map(RowSource::Read))
            .collect();
        if let Some(top) = plan.top {
            if rows.get(above).map(RowSource::id) != Some(top) {
                return Err(Halt::Lost);
            }
            if rows.len() - above < plan.rows {
                return Err(Halt::Short);
            }
        }
        let placement = plan.place(above, rows.len());
        Ok(Whole {
            rows,
            painted: self.painted,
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
            Outcome::Ready(Shown::of(Measured {
                plan,
                first,
                above,
                limit,
            }))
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
