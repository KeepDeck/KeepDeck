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
//! - **No read for nothing.** A rectangle with no columns, or with every line
//!   of it above or below the frame, draws nothing: its corners are taken
//!   only from what is at hand. That way a press keeps its anchor while the
//!   row is shown, before a drag takes it away.

use keepdeck_vt::{Need, RenderView, RowStart};

use super::seating::Stamp;
use super::{ViewId, Views};
use crate::domain::frame::area::{row_holding, Area, Corner};
use crate::domain::frame::shown::RowSource;
use crate::domain::frame::TextPoint;

/// The row of the history found to hold `point`, on the screen of `stamp`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept {
    point: TextPoint,
    row: RowStart,
    stamp: Stamp,
}

/// What is known of the last rectangle's two corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Corners([Option<Kept>; 2]);

impl Corners {
    fn row(&self, point: TextPoint, now: &Stamp) -> Option<RowStart> {
        let mut kept = self.0.iter().flatten();
        kept.find(|kept| kept.point == point && kept.stamp.keeps(now, point.line))
            .map(|kept| kept.row)
    }
}

impl Views {
    /// What the rectangle between `points` covers in `view`, whose frame
    /// shows `rows` of the `screen` stamped `now`; none when it draws nothing
    /// there, or a line of its corners is not held. With a record missing to
    /// tell a corner, the other one, if found, is kept for the next call.
    pub(crate) fn area(
        &mut self,
        view: ViewId,
        screen: &RenderView<'_>,
        now: &Stamp,
        points: [TextPoint; 2],
        rows: &[RowSource<'_>],
    ) -> Result<Option<Area>, Need> {
        let Some(row) = self.rows.get_mut(&view) else {
            return Ok(None);
        };
        let draws = draws(points, rows);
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
        row.corners = Corners([kept(0), kept(1)]);
        if !draws {
            return Ok(None);
        }
        match found {
            // No record would bring back a line that is gone.
            [Ok(None), _] | [_, Ok(None)] => Ok(None),
            [Err(need), _] | [_, Err(need)] => Err(need),
            [Ok(Some(a)), Ok(Some(b))] => {
                let width = screen.width();
                let [from, to] = points;
                Ok(Some(Area::between(
                    Corner::of(from, a, width),
                    Corner::of(to, b, width),
                )))
            }
        }
    }
}

/// Whether the rectangle between `points` may show on `rows`, as far as the
/// points alone tell.
fn draws([a, b]: [TextPoint; 2], rows: &[RowSource<'_>]) -> bool {
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return false;
    };
    a.col != b.col
        && a.line.max(b.line) >= first.id().line
        && a.line.min(b.line) <= last.id().line
}
