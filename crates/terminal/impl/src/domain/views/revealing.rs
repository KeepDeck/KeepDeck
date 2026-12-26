//! Seat a view its search moved to a hit, and one that stays where that put
//! it, by steps from the rows themselves: the history is never counted.
//!
//! - **Where the hit stands.** Its row is the one that holds its first cell
//!   at the view's width ([`RenderView::row_holding`]), looked for anew at
//!   another width. A view that shows it far enough inside
//!   ([`search::inset`]) stays, on a whole row; else its top is stepped to
//!   from the hit's row. Nothing between the view and a far hit is read.
//! - **The bottom.** The top is no lower than that of the newest rows, told
//!   from the last row at every pass, as output moves it.
//! - **A record missing** suspends the search for the place with the rows
//!   found so far ([`Progress`]), so that going on needs none of the records
//!   they were found in, pushed out of memory meanwhile or not.

use keepdeck_vt::{Need, RenderView, RowId, Seek, SeekFrom, SeekResult};

use super::published::Published;
use super::relative::{self, Walked};
use super::{Draw, Position};
use crate::domain::frame::TextPoint;
use crate::domain::search::{self, Inset};

/// What is found of the place so far. Output and eviction leave it as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    /// The way to where the view stands, while a record of it is missing.
    walk: Option<relative::Progress>,
    /// Where the view stands before the hit takes it.
    stands: Option<Position>,
    /// The hit's row, once its line is the history's: a live line may be
    /// written over, and is in memory to be asked again.
    hit: Option<RowId>,
    /// The first and the last row a hit may stand on for the view to stay.
    near: Option<RowId>,
    far: Option<RowId>,
    step: Option<Step>,
}

/// A step suspended at a missing record: `seek` goes on with the one `by`
/// rows from `from`, and with no other.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    from: SeekFrom,
    by: i64,
    seek: Seek,
}

/// Where `draw`'s view stands to show the hit its search moved to, or where
/// it stays, revealed before. `stand` tells where it stands by what it owes
/// or where its thumb takes it, its top below the bottom's or not, and goes
/// on from its own progress; none while that waits for the exact height, and
/// then this is none too. `shown` is the frame on screen while it stands.
pub(super) fn seat(
    screen: &RenderView<'_>,
    draw: &Draw,
    wipes: u64,
    shown: Option<&Published>,
    progress: Option<Progress>,
    stand: impl FnOnce(Option<relative::Progress>) -> Option<Walked<relative::Progress>>,
) -> Option<Walked<Progress>> {
    let mut progress = progress.unwrap_or_default();
    match progress.place(screen, draw, wipes, shown, stand) {
        Ok(position) => Some(Walked::Ready(draw.seated(position?))),
        Err(need) => Some(Walked::Need {
            need,
            progress: Box::new(progress),
        }),
    }
}

impl Progress {
    fn place(
        &mut self,
        screen: &RenderView<'_>,
        draw: &Draw,
        wipes: u64,
        shown: Option<&Published>,
        stand: impl FnOnce(Option<relative::Progress>) -> Option<Walked<relative::Progress>>,
    ) -> Result<Option<Position>, Need> {
        let last = i64::from(draw.rows.max(1)) - 1;
        let bottom = match self.step(screen, SeekFrom::Last, -last)? {
            Some((row, false)) => row,
            // No history above the screen.
            Some((_, true)) | None => return Ok(Some(Position::Follow)),
        };
        let stands = match self.stands {
            Some(position) => position,
            None => match stand(self.walk.take()) {
                None => return Ok(None),
                Some(Walked::Ready(seated)) => *self.stands.insert(seated.position),
                Some(Walked::Need { need, progress }) => {
                    self.walk = Some(*progress);
                    return Err(need);
                }
            },
        };
        let Some(point) = draw.reveal else {
            return Ok(Some(no_lower(stands, bottom)));
        };
        let top = match stands {
            Position::Follow => bottom,
            Position::Pinned { top, .. } => top.min(bottom),
        };
        let top = match self.hit(screen, point)? {
            Some(hit) => self.shows(screen, draw, shown, top, hit)?.min(bottom),
            None => top,
        };
        Ok(Some(Position::Pinned {
            top: self.held(screen, top)?,
            cell: None,
            into: 0.0,
            wipes,
            revealed: true,
        }))
    }

    /// The row the hit at `point` starts on; none once its line is not held.
    fn hit(&mut self, screen: &RenderView<'_>, point: TextPoint) -> Result<Option<RowId>, Need> {
        if self.hit.is_none() {
            let Some(row) = screen.row_holding(point.line, point.col)? else {
                return Ok(None);
            };
            if row.id.line >= screen.live() {
                return Ok(Some(row.id));
            }
            self.hit = Some(row.id);
        }
        Ok(self.hit)
    }

    /// The top row of a view standing at `top` once it shows row `hit`, as
    /// [`search::reveal`] says of rows counted; `top` when `hit` left.
    fn shows(
        &mut self,
        screen: &RenderView<'_>,
        draw: &Draw,
        shown: Option<&Published>,
        top: RowId,
        hit: RowId,
    ) -> Result<RowId, Need> {
        let Inset { near, far } = search::inset(usize::from(draw.rows));
        let (near, far) = (near as i64, far as i64);
        let above = hit < top || hit < self.near(screen, shown, top, near)?;
        let by = if above {
            -far
        } else if hit > self.far(screen, shown, top, (near, far))? {
            -near
        } else {
            return Ok(top);
        };
        let reached = self.step(screen, SeekFrom::Row(hit), by)?;
        Ok(reached.map_or(top, |(row, _)| row))
    }

    fn near(
        &mut self,
        screen: &RenderView<'_>,
        shown: Option<&Published>,
        top: RowId,
        near: i64,
    ) -> Result<RowId, Need> {
        if let Some(row) = self.near {
            return Ok(row);
        }
        let row = self.below(screen, shown, top, near)?;
        Ok(*self.near.insert(row))
    }

    fn far(
        &mut self,
        screen: &RenderView<'_>,
        shown: Option<&Published>,
        top: RowId,
        (near, far): (i64, i64),
    ) -> Result<RowId, Need> {
        if let Some(row) = self.far {
            return Ok(row);
        }
        let from = self.near(screen, shown, top, near)?;
        let row = self.below(screen, shown, from, far - near)?;
        Ok(*self.far.insert(row))
    }

    /// The row `by` rows below `from`, the frame on screen sparing the
    /// records of the rows it shows. The oldest row stands for one evicted.
    fn below(
        &mut self,
        screen: &RenderView<'_>,
        shown: Option<&Published>,
        from: RowId,
        by: i64,
    ) -> Result<RowId, Need> {
        let (row, left) = shown.map_or((from, by), |shown| shown.below(from, by));
        if left == 0 {
            return Ok(row);
        }
        if let Some((row, _)) = self.step(screen, SeekFrom::Row(row), left)? {
            return Ok(row);
        }
        let oldest = self.step(screen, SeekFrom::First, by)?;
        Ok(oldest.map_or(from, |(row, _)| row))
    }

    /// `top`, or the oldest row held once it is evicted.
    fn held(&mut self, screen: &RenderView<'_>, top: RowId) -> Result<RowId, Need> {
        if top.line >= screen.first() {
            return Ok(top);
        }
        let oldest = self.step(screen, SeekFrom::First, 0)?;
        Ok(oldest.map_or(top, |(row, _)| row))
    }

    /// The row `by` rows from `from`, or the nearest one to it held, and
    /// whether it is the first one held; none when `from` is not held. A step
    /// suspended before goes on from where it stopped.
    fn step(
        &mut self,
        screen: &RenderView<'_>,
        from: SeekFrom,
        by: i64,
    ) -> Result<Option<(RowId, bool)>, Need> {
        let begun = self.step.filter(|step| step.from == from && step.by == by);
        let reached = match begun {
            Some(step) => {
                self.step = None;
                match screen.resume_step(step.seek) {
                    // The row it stopped at is evicted.
                    SeekResult::Lost => screen.step(from, by),
                    reached => reached,
                }
            }
            None => screen.step(from, by),
        };
        match reached {
            SeekResult::Reached {
                position, first, ..
            } => Ok(Some((position, first))),
            SeekResult::Need { need, resume } => {
                self.step = Some(Step {
                    from,
                    by,
                    seek: resume,
                });
                Err(need)
            }
            SeekResult::Lost | SeekResult::Empty => Ok(None),
        }
    }
}

/// `position`, its top no lower than `bottom`, the top of the newest rows.
fn no_lower(position: Position, bottom: RowId) -> Position {
    match position {
        Position::Pinned {
            top,
            wipes,
            revealed,
            ..
        } if top > bottom => Position::Pinned {
            top: bottom,
            cell: None,
            into: 0.0,
            wipes,
            revealed,
        },
        position => position,
    }
}
