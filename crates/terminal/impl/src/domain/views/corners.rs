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
//! - **No read for nothing.** A rectangle with no columns, or with every line
//!   of it above or below the frame, draws nothing: its corners are taken
//!   only from what is at hand. That way a press keeps its anchor while the
//!   row is shown, before a drag takes it away.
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
use crate::domain::frame::area::{row_holding, Area, Corner};
use crate::domain::frame::shown::RowSource;
use crate::domain::frame::{Highlight, Shape, TextPoint};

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

/// What is known of the last rectangle's two corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Corners {
    kept: [Option<Kept>; 2],
    /// The corner whose record could not be read, and that record.
    refused: Option<(TextPoint, Reserve)>,
}

impl Corners {
    fn row(&self, point: TextPoint, now: &Stamp) -> Option<RowStart> {
        let mut kept = self.kept.iter().flatten();
        kept.find(|kept| kept.point == point && kept.stamp.keeps(now, point.line))
            .map(|kept| kept.row)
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
        !self.corner(point).is_some_and(|rect| rect.has())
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
        let (Some(rect), Some(row)) = (draw.rectangle(), self.rows.get_mut(&draw.view)) else {
            return Ok(None);
        };
        let points = [rect.start, rect.end];
        let draws = draws(rect, rows);
        let found = points.map(|point| {
            let at_hand = row.corners.row(point, now);
            match at_hand.or_else(|| row_holding(rows, point)) {
                None if draws => screen.row_holding(point.line, point.col),
                at_hand => Ok(at_hand),
            }
        });
        let live = screen.live();
        let kept = |index: usize| {
            let point = points[index];
            let row = found[index].ok().flatten()?;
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
        let width = screen.width();
        let corner = |index: usize| {
            let row = found[index].ok().flatten()?;
            Some(Corner::of(points[index], row, width))
        };
        Ok(corner(0).zip(corner(1)).map(|(a, b)| Area::between(a, b)))
    }
}

/// Whether `rect` may show on `rows`, as far as its points alone tell.
fn draws(rect: &Highlight, rows: &[RowSource<'_>]) -> bool {
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return false;
    };
    let (a, b) = (rect.start.line, rect.end.line);
    rect.has() && a.max(b) >= first.id().line && a.min(b) <= last.id().line
}
