//! Where the corners of a view's rectangle stand at its width: each on the
//! row of its line that holds its cell, which may be far from the rows shown.
//! A corner is a boundary and the cell whose row it is on
//! ([`Selection::corners`]): all that is found, kept, asked for or refused
//! here is of that cell, and only the column is the boundary's.
//!
//! - **One line tells a corner.** The history is not counted for it. It is
//!   taken from what was found before, else from the rows of the frame, else
//!   from the screen, which may miss the line's record.
//! - **Found once.** Both corners found in the history are kept while the
//!   point is the same and its row stays as it is ([`Stamp::keeps`]): a new
//!   target of the view or other colours change neither. So two corners in
//!   two records need not have both at once. A row of the live screen is
//!   never kept: output moves it, and it is always at hand.
//! - **Asked for with the frame.** The rows come first, then the corners: a
//!   record missing for one holds the frame back as one of a row does, with
//!   the rows read so far ([`Views::gather`]). A frame only refreshed asks
//!   for nothing: it stays as it was, and a whole one is drawn after it
//!   ([`Event::Unrefreshed`](super::Event::Unrefreshed)), unless the view
//!   waits for a record already.
//! - **Empty by its columns.** A line's cells are counted on across its
//!   rows, so two points may be at one cell of their lines and in two
//!   columns, or the other way round. A rectangle between two points may have
//!   something in it until both columns are known, and by them it has or has
//!   not: the frame, a copy and the page go by that ([`Row::selects`]). A
//!   column is known by where the corner's row starts. The pointer tells that
//!   of the corner it moves, by the row on screen, and each frame of those it
//!   finds. It stands for one width and one revision of the screen.
//! - **No read for nothing.** A rectangle known to have no columns, or with
//!   every line of it above or below the frame, draws nothing: no record is
//!   asked for to find its corners. That way a press keeps its anchor while
//!   the row is shown, before a drag takes it away.
//! - **Waited for while it is a corner.** Once the selection has no use for
//!   the corner a frame waits for, the read is withdrawn and the frame drawn
//!   whole. The other corner may move meanwhile: the read goes on.
//! - **A refused record costs the rectangle alone.** The frame shows its
//!   text without it, and the selection stays. That record is not asked for
//!   again for this corner until the view has another target or the
//!   selection another corner there. A frame whose own text was refused asks
//!   for no corner either.

use keepdeck_vt::{Need, RenderView, Reserve, RowStart};

use super::seating::Stamp;
use super::tinting::Laid;
use super::{Draw, FrameRead, Row, ViewId, Views};
use crate::domain::frame::area::{column, row_holding, Area, Corner};
use crate::domain::frame::shown::RowSource;
use crate::domain::frame::TextPoint;
use crate::domain::pointer::TextHit;
use crate::domain::selection::{Selection, Unit};

/// The record missing to tell the row of a corner of cell `point`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Missing {
    pub point: TextPoint,
    pub need: Need,
}

/// The row of the history found to hold `point`, on the screen of `stamp`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept {
    point: TextPoint,
    row: RowStart,
    stamp: Stamp,
}

/// The cell the row of `point` starts at in a view `width` wide, as it was
/// last told, at `revision` of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Start {
    point: TextPoint,
    width: usize,
    revision: u64,
    cell: u32,
}

/// What is known of the last rectangle's two corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Corners {
    kept: [Option<Kept>; 2],
    starts: [Option<Start>; 2],
    /// The corner whose record could not be read, and that record.
    refused: Option<(TextPoint, Reserve)>,
}

impl Corners {
    fn row(&self, point: TextPoint, now: &Stamp) -> Option<RowStart> {
        let mut kept = self.kept.iter().flatten();
        kept.find(|kept| kept.point == point && kept.stamp.keeps(now, point.line))
            .map(|kept| kept.row)
    }

    /// Where the row of `point` starts in a view `width` wide, if it is known:
    /// a line's first cell starts a row at any width.
    fn start(&self, point: TextPoint, width: usize) -> Option<u32> {
        if point.col == 0 {
            return Some(0);
        }
        let mut starts = self.starts.iter().flatten();
        starts
            .find(|start| start.point == point && start.width == width)
            .map(|start| start.cell)
    }

    /// The rows of `points`, the corners' cells, start where `told`, and those
    /// not told now where they are known to.
    fn tell_starts(
        &mut self,
        points: [TextPoint; 2],
        told: [Option<u32>; 2],
        width: usize,
        revision: u64,
    ) {
        self.starts = [0, 1].map(|index| {
            let point = points[index];
            let cell = told[index].or_else(|| self.start(point, width))?;
            Some(Start {
                point,
                width,
                revision,
                cell,
            })
        });
    }

    /// Forgets the starts told at another revision than `revision`.
    pub(super) fn keep_starts(&mut self, revision: u64) {
        self.starts = self
            .starts
            .map(|start| start.filter(|start| start.revision == revision));
    }

    /// Forgets every start: lines have other numbers now, and a corner may be
    /// where the other one was.
    pub(super) fn forget_starts(&mut self) {
        self.starts = [None, None];
    }

    /// Where `corners` stand in a view `width` wide, if it is known of both:
    /// the point each one's row starts at, and the column there.
    fn stand(&self, corners: [Unit; 2], width: usize) -> Option<[(TextPoint, u32); 2]> {
        let stand = |corner: Unit| {
            let col = self.start(corner.start, width)?;
            let row = TextPoint {
                col,
                ..corner.start
            };
            Some((row, column(corner.end, col, width)))
        };
        let [a, b] = corners;
        Some([stand(a)?, stand(b)?])
    }

    /// Whether `corners` are one, or are known to have one column.
    fn meet(&self, corners: [Unit; 2], width: usize) -> bool {
        let stand = self.stand(corners, width);
        corners[0] == corners[1] || stand.is_some_and(|[(_, a), (_, b)]| a == b)
    }

    /// The record of `need`, asked for to find `point`, could not be read.
    pub(super) fn refuse(&mut self, point: TextPoint, need: Need) {
        self.refused = Some((point, need.reserve));
    }

    /// What could not be read may be asked for again.
    pub(super) fn forgive(&mut self) {
        self.refused = None;
    }

    fn refuses(&self, missing: &Missing) -> bool {
        self.refused == Some((missing.point, missing.need.reserve))
    }
}

impl Row {
    /// Whether its frame waits for a corner it has no use for any more.
    pub(super) fn waits_for_gone_corner(&self) -> bool {
        let FrameRead::Waiting {
            laid: Some(Laid::Corner(point)),
            ..
        } = self.read
        else {
            return false;
        };
        !self.has_corner(point) || !self.selects()
    }

    /// Whether `selection` is a rectangle known to have no column at its
    /// width.
    pub(super) fn is_known_empty(&self, selection: &Selection) -> bool {
        let width = self.grid.cols.into();
        selection
            .corners()
            .is_some_and(|corners| self.corners.meet(corners, width))
    }

    /// Whether its selection is small ([`Selection::small`]): a rectangle is
    /// with both corners known to be on one row, as one cell of the line apart
    /// they may be on two, with the whole width between them.
    pub(super) fn is_small(&self) -> bool {
        let Some(selection) = self.selection else {
            return true;
        };
        let one_row = |corners: [Unit; 2]| {
            let stand = self.corners.stand(corners, self.grid.cols.into());
            corners[0].start == corners[1].start || stand.is_some_and(|[(a, _), (b, _)]| a == b)
        };
        selection.small() && selection.corners().is_none_or(one_row)
    }

    /// Whether its selection holds the pointer at `text`, on column `col` of
    /// the view: a rectangle by its rows and columns, and in reading order, as
    /// a run, while they are not known.
    pub(super) fn holds(&self, text: &TextHit, col: usize) -> bool {
        let Some(selection) = self.selection.filter(|_| self.selects()) else {
            return false;
        };
        let stand = selection
            .corners()
            .and_then(|corners| self.corners.stand(corners, self.grid.cols.into()));
        let Some([(a, from), (b, to)]) = stand else {
            return selection.holds(text.point);
        };
        let cols = from.min(to) as usize..from.max(to) as usize;
        (a.min(b)..=a.max(b)).contains(&text.row.start) && cols.contains(&col)
    }

    /// The corner of its rectangle the pointer was just put on stands where
    /// `text` tells, at `revision` of the screen.
    pub(super) fn stand_corner(&mut self, text: &TextHit, revision: u64) {
        let Some(corners) = self.selection.as_ref().and_then(Selection::corners) else {
            return;
        };
        let put = text.corner(self.grid.cols);
        let told = corners.map(|corner| (corner == put).then_some(text.row.start.col));
        let points = corners.map(|corner| corner.start);
        self.corners
            .tell_starts(points, told, self.grid.cols.into(), revision);
    }

    /// Lets go of what was refused for a corner it no longer has.
    pub(super) fn forgive_gone_corner(&mut self) {
        let refused = self.corners.refused;
        if refused.is_some_and(|(point, _)| !self.has_corner(point)) {
            self.corners.forgive();
        }
    }

    /// Whether a corner of its rectangle is of cell `point`.
    fn has_corner(&self, point: TextPoint) -> bool {
        let corners = self.selection.as_ref().and_then(Selection::corners);
        corners.is_some_and(|corners| corners.iter().any(|corner| corner.start == point))
    }
}

impl Views {
    /// What the rectangle selected in `draw`'s view covers in it
    /// ([`area_between`](Self::area_between)); none when there is none.
    pub(crate) fn area(
        &mut self,
        draw: &Draw,
        screen: &RenderView<'_>,
        now: &Stamp,
        rows: &[RowSource<'_>],
    ) -> Result<Option<Area>, Missing> {
        let row = self.rows.get(&draw.view);
        let selection = row.and_then(|row| row.selection.as_ref());
        match selection.and_then(Selection::corners) {
            Some(corners) => self.area_between(draw.view, corners, screen, now, rows),
            None => Ok(None),
        }
    }

    /// What a rectangle between `corners` covers in `view`, whose frame shows
    /// `rows` of the `screen` stamped `now`; none when it draws nothing there,
    /// a line of its corners is not held, or a record missing to tell one is
    /// not to be asked for. With one to ask for, the other corner, if found,
    /// is kept for the next call.
    pub(crate) fn area_between(
        &mut self,
        view: ViewId,
        corners: [Unit; 2],
        screen: &RenderView<'_>,
        now: &Stamp,
        rows: &[RowSource<'_>],
    ) -> Result<Option<Area>, Missing> {
        let revision = self.revision();
        let Some(row) = self.rows.get_mut(&view) else {
            return Ok(None);
        };
        let points = corners.map(|corner| corner.start);
        let (live, width) = (screen.live(), screen.width());
        let starts = |rows: [Option<RowStart>; 2]| rows.map(|row| row.map(|row| row.start));
        // The live screen's rows may have moved, and cost no record.
        let at_hand = points.map(|point| {
            let known = row.corners.row(point, now);
            known.or_else(|| row_holding(rows, point)).or_else(|| {
                let live = Some(point).filter(|point| point.line >= live)?;
                screen.row_holding(live.line, live.col).ok()?
            })
        });
        row.corners.keep_starts(revision);
        row.corners
            .tell_starts(points, starts(at_hand), width, revision);
        let draws = !row.corners.meet(corners, width) && crosses(points, rows);
        let found = [0, 1].map(|index| match at_hand[index] {
            None if draws => screen.row_holding(points[index].line, points[index].col),
            at_hand => Ok(at_hand),
        });
        let rows = found.map(|found| found.ok().flatten());
        row.corners
            .tell_starts(points, starts(rows), width, revision);
        let kept = |index: usize| {
            let point = points[index];
            let row = rows[index]?;
            (point.line < live).then_some(Kept {
                point,
                row,
                stamp: *now,
            })
        };
        row.corners.kept = [kept(0), kept(1)];
        // No record would bring back a line that is gone.
        if !draws || found.contains(&Ok(None)) {
            return Ok(None);
        }
        let missing: Vec<Missing> = points
            .into_iter()
            .zip(found)
            .filter_map(|(point, found)| found.err().map(|need| Missing { point, need }))
            .collect();
        if let Some(&first) = missing.first() {
            let refused = matches!(row.read, FrameRead::Failed { .. })
                || missing.iter().any(|missing| row.corners.refuses(missing));
            return if refused { Ok(None) } else { Err(first) };
        }
        let corner = |index: usize| Some(Corner::of(corners[index].end, rows[index]?, width));
        Ok(corner(0).zip(corner(1)).map(|(a, b)| Area::between(a, b)))
    }
}

/// Whether a rectangle with its corners in the lines of `points` may show on
/// `rows`, as far as those lines tell.
fn crosses(points: [TextPoint; 2], rows: &[RowSource<'_>]) -> bool {
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return false;
    };
    let [a, b] = points.map(|point| point.line);
    a.max(b) >= first.id().line && a.min(b) <= last.id().line
}
