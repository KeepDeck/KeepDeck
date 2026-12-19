//! The exact height of all that the main buffer held when a count began,
//! and a row chosen by its index in it: the stored lines, counted in
//! portions, then the ring's rows of that moment, wherever they are by now.
//! Rows printed since are in neither. The count and the rows chosen by it
//! stand while the same buffer is shown, keeps its geometry and has its
//! history not wiped: the caller drops them otherwise, as nothing here tells.

use std::ops::Range;

use super::live::{LiveLeft, LiveRows, TargetRow};
use super::Screen;
use crate::lines::{CountedLines, HeightStep, HeightWalk, IndexedRow, Need, Seek};

/// How far the exact height is counted
/// ([`RenderView::exact_height`](crate::RenderView::exact_height)).
///
/// It and every row chosen by it hold for one screen: a resize, a switch to
/// or from the alternate screen and a wipe of the history
/// ([`VtEmulator::wipes`](crate::VtEmulator::wipes)) end them. The caller
/// drops them then: they are not checked, and would lead to other rows.
#[derive(Debug)]
pub struct ExactHeight {
    walk: HeightWalk,
    live: LiveRows,
}

/// Why the exact height is not counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoHeight {
    /// The alternate screen is shown: it keeps no history.
    Alternate,
    /// ED3 or RIS set the history aside until the frame is closed
    /// ([`VtEmulator::close_frame`](crate::VtEmulator::close_frame)): the
    /// count can begin after that. The only reason that passes by itself.
    Pending,
    /// The rows no longer fit in the count.
    Unknown,
}

/// What a portion of the count came to.
pub enum ExactStep<'a> {
    /// All is counted.
    Done(ExactRows<'a>),
    /// More is left for another portion.
    Paused,
    /// Load this record and count on.
    Need(Need),
    /// Nothing held when the count began is held now.
    Lost,
    /// The rows do not fit in the count.
    Unknown,
}

/// The whole height, counted. Only a finished count gives it, and it borrows
/// the screen: a row is chosen among the very rows it counted, before any of
/// them can leave.
pub struct ExactRows<'a> {
    stored: CountedLines<'a>,
    live: LiveRows,
    /// The places of the live rows still held.
    left: Range<u64>,
    rows: u64,
}

impl ExactRows<'_> {
    /// How many rows there are, the screen's among them.
    pub fn rows(&self) -> u64 {
        self.rows
    }

    /// Row `index` from the oldest; none past the last.
    pub fn target(&self, index: u64) -> Option<ExactTarget> {
        let Some(live) = index.checked_sub(self.stored.rows()) else {
            return self.stored.seek(index).map(|seek| ExactTarget(Target::Stored(seek)));
        };
        let place = self.left.start.checked_add(live)?;
        self.left.contains(&place).then_some(ExactTarget(Target::Live {
            rows: self.live,
            place,
            width: self.stored.width(),
        }))
    }
}

/// A chosen row, whatever leaves or is printed after the choice. It holds as
/// long as its [`ExactHeight`] would, which it does not need any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactTarget(Target);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// A row of the lines stored when the count began, as far as it is
    /// looked for.
    Stored(Seek),
    /// The row at `place` of those that were live then.
    Live {
        rows: LiveRows,
        place: u64,
        width: usize,
    },
}

impl Screen {
    /// Begins to count the height at `width` of all held now. Lines set
    /// aside by a wipe put it off: the frame's close numbers the lines anew.
    pub(crate) fn exact_height(&self, width: usize) -> Result<ExactHeight, NoHeight> {
        let store = self.store.as_ref().ok_or(NoHeight::Alternate)?;
        if store.has_pending() {
            return Err(NoHeight::Pending);
        }
        let live = self.live_rows().ok_or(NoHeight::Unknown)?;
        Ok(ExactHeight {
            walk: store.height_walk(width, live.until()),
            live,
        })
    }

    /// Counts the next portion.
    pub(crate) fn count_exact<'a>(&'a self, height: &'a mut ExactHeight) -> ExactStep<'a> {
        let Some(store) = &self.store else {
            return ExactStep::Unknown;
        };
        let live = height.live;
        let left = match self.live_left(&live) {
            LiveLeft::Held(left) => left,
            LiveLeft::Lost => return ExactStep::Lost,
            LiveLeft::Unknown => return ExactStep::Unknown,
        };
        let stored = match store.count_height(&mut height.walk) {
            HeightStep::Done(stored) => stored,
            HeightStep::Paused => return ExactStep::Paused,
            HeightStep::Need(need) => return ExactStep::Need(need),
            HeightStep::Overflow => return ExactStep::Unknown,
        };
        match stored.rows().checked_add(left.end - left.start) {
            Some(rows) => ExactStep::Done(ExactRows {
                stored,
                live,
                left,
                rows,
            }),
            None => ExactStep::Unknown,
        }
    }

    /// Where `target` is now. A live row moves into the history and its
    /// line may join or split there, so it is asked for anew each time
    /// before it is shown. After a miss the same row is looked for on.
    pub(crate) fn target_row(&self, target: &mut ExactTarget) -> TargetRow {
        let Some(store) = &self.store else {
            return TargetRow::Unknown;
        };
        match &mut target.0 {
            Target::Stored(seek) => match store.indexed_row(*seek) {
                IndexedRow::Found(row) => TargetRow::Found(row),
                IndexedRow::Need { need, resume } => {
                    *seek = resume;
                    TargetRow::Need(need)
                }
                IndexedRow::Lost => TargetRow::Lost,
            },
            Target::Live { rows, place, width } => self.live_row(rows, *place, *width),
        }
    }
}
