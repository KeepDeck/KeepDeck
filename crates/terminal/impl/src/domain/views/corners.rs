//! Where the corners of a view's rectangle stand at its width: each on the
//! row of its line that holds its cell, which may be far from the rows shown.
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
//!   not: the frame, a copy and the page go by that ([`Row::selects`]). The
//!   pointer tells the column of the corner it moves, by the row on screen,
//!   and each frame those it finds. They stand for one width and one
//!   revision of the screen.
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
use super::{Draw, FrameRead, Row, Views};
use crate::domain::frame::area::{column, row_holding, Area, Corner};
use crate::domain::frame::shown::RowSource;
use crate::domain::frame::{Highlight, Shape, TextPoint};
use crate::domain::pointer::TextHit;
use crate::domain::selection::Selection;

/// The record missing to tell where a corner at `point` stands.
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

/// The column a corner at `point` has in a view `width` wide, as it was last
/// told, at `revision` of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Column {
    point: TextPoint,
    width: usize,
    revision: u64,
    col: u32,
}

/// What is known of the last rectangle's two corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Corners {
    kept: [Option<Kept>; 2],
    columns: [Option<Column>; 2],
    /// The corner whose record could not be read, and that record.
    refused: Option<(TextPoint, Reserve)>,
}

impl Corners {
    fn row(&self, point: TextPoint, now: &Stamp) -> Option<RowStart> {
        let mut kept = self.kept.iter().flatten();
        kept.find(|kept| kept.point == point && kept.stamp.keeps(now, point.line))
            .map(|kept| kept.row)
    }

    /// The column of `point` in a view `width` wide, if it is known: a line's
    /// first cell is in the first one at any width.
    fn column(&self, point: TextPoint, width: usize) -> Option<u32> {
        if point.col == 0 {
            return Some(0);
        }
        let mut columns = self.columns.iter().flatten();
        columns
            .find(|column| column.point == point && column.width == width)
            .map(|column| column.col)
    }

    /// The columns of the corners at `points` are those `told`, and those not
    /// told now stay as they are known.
    fn tell_columns(
        &mut self,
        points: [TextPoint; 2],
        told: [Option<u32>; 2],
        width: usize,
        revision: u64,
    ) {
        self.columns = [0, 1].map(|index| {
            let point = points[index];
            let col = told[index].or_else(|| self.column(point, width))?;
            Some(Column {
                point,
                width,
                revision,
                col,
            })
        });
    }

    /// Forgets the columns told at another revision than `revision`.
    pub(super) fn keep_columns(&mut self, revision: u64) {
        self.columns = self
            .columns
            .map(|column| column.filter(|column| column.revision == revision));
    }

    /// Forgets every column: lines have other numbers now, and a corner may
    /// be where the other one was.
    pub(super) fn forget_columns(&mut self) {
        self.columns = [None, None];
    }

    /// Whether the corners at `points` are known to have one column.
    fn meet(&self, points: [TextPoint; 2], width: usize) -> bool {
        let [a, b] = points.map(|point| self.column(point, width));
        a.is_some() && a == b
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
        self.corner(point).is_none() || !self.selects()
    }

    /// Whether `selection` is a rectangle known to have no column at its
    /// width.
    pub(super) fn is_known_empty(&self, selection: &Selection) -> bool {
        let points = selection.range().into();
        selection.rect && self.corners.meet(points, self.grid.cols.into())
    }

    /// The corner of its rectangle the pointer was just put on stands where
    /// `text` tells, at `revision` of the screen.
    pub(super) fn stand_corner(&mut self, text: &TextHit, revision: u64) {
        let Some(rect) = self.selection.filter(|selection| selection.rect) else {
            return;
        };
        let points: [TextPoint; 2] = rect.range().into();
        let width = self.grid.cols.into();
        let told = points.map(|point| (point == text.point).then(|| text.column(width)));
        self.corners.tell_columns(points, told, width, revision);
    }

    /// Lets go of what was refused for a corner it no longer has.
    pub(super) fn forgive_gone_corner(&mut self) {
        let refused = self.corners.refused;
        if refused.is_some_and(|(point, _)| self.corner(point).is_none()) {
            self.corners.forgive();
        }
    }

    /// The rectangle selected in it, if `point` is a corner of it.
    fn corner(&self, point: TextPoint) -> Option<Highlight> {
        self.selected()
            .filter(|rect| rect.shape == Shape::Rect && (rect.start == point || rect.end == point))
    }
}

impl Views {
    /// What `draw`'s rectangle covers in its view, whose frame shows `rows`
    /// of the `screen` stamped `now`; none when there is none, it draws
    /// nothing there, a line of its corners is not held, or a record missing
    /// to tell one is not to be asked for. With one to ask for, the other
    /// corner, if found, is kept for the next call.
    pub(crate) fn area(
        &mut self,
        draw: &Draw,
        screen: &RenderView<'_>,
        now: &Stamp,
        rows: &[RowSource<'_>],
    ) -> Result<Option<Area>, Missing> {
        let revision = self.revision();
        let (Some(rect), Some(row)) = (draw.rectangle(), self.rows.get_mut(&draw.view)) else {
            return Ok(None);
        };
        let points = [rect.start, rect.end];
        let (live, width) = (screen.live(), screen.width());
        let columns = |rows: [Option<RowStart>; 2]| {
            [0, 1].map(|index| Some(column(points[index], rows[index]?.start, width)))
        };
        // The live screen's rows may have moved, and cost no record.
        let at_hand = points.map(|point| {
            let known = row.corners.row(point, now);
            known.or_else(|| row_holding(rows, point)).or_else(|| {
                let live = Some(point).filter(|point| point.line >= live)?;
                screen.row_holding(live.line, live.col).ok()?
            })
        });
        row.corners.keep_columns(revision);
        row.corners
            .tell_columns(points, columns(at_hand), width, revision);
        let draws = rect.has() && !row.corners.meet(points, width) && crosses(rect, rows);
        let found = [0, 1].map(|index| match at_hand[index] {
            None if draws => screen.row_holding(points[index].line, points[index].col),
            at_hand => Ok(at_hand),
        });
        let rows = found.map(|found| found.ok().flatten());
        row.corners
            .tell_columns(points, columns(rows), width, revision);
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
        let corner = |index: usize| Some(Corner::of(points[index], rows[index]?, width));
        Ok(corner(0).zip(corner(1)).map(|(a, b)| Area::between(a, b)))
    }
}

/// Whether `rect` may show on `rows`, as far as its lines alone tell.
fn crosses(rect: &Highlight, rows: &[RowSource<'_>]) -> bool {
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return false;
    };
    let (a, b) = (rect.start.line, rect.end.line);
    a.max(b) >= first.id().line && a.min(b) <= last.id().line
}
