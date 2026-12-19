//! The exact height of all that the main buffer held when a count began,
//! and a row chosen by its index in it: the stored lines, counted in
//! portions, then the ring's rows of that moment, wherever they are by now.
//! Rows printed since are in neither. The count and the rows chosen by it
//! stand while the buffer keeps its geometry and its history is not wiped:
//! the caller drops them otherwise.

use std::ops::Range;

use super::live::{LiveLeft, LiveRows, TargetRow};
use super::Screen;
use crate::lines::{CountedLines, HeightStep, HeightWalk, IndexedRow, Need, Seek};

/// How far the exact height is counted.
#[derive(Debug)]
pub(crate) struct ExactHeight {
    walk: HeightWalk,
    live: LiveRows,
}

/// What a portion of the count came to.
pub(crate) enum ExactStep<'a> {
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

/// The whole height, counted. It borrows the screen, so a row is chosen
/// among the very rows it counted, before any of them can leave.
pub(crate) struct ExactRows<'a> {
    stored: CountedLines<'a>,
    live: LiveRows,
    /// The places of the live rows still held.
    left: Range<u64>,
    rows: u64,
}

impl ExactRows<'_> {
    pub(crate) fn rows(&self) -> u64 {
        self.rows
    }

    /// Row `index` from the oldest; none past the last.
    pub(crate) fn target(&self, index: u64) -> Option<Target> {
        let Some(live) = index.checked_sub(self.stored.rows()) else {
            return self.stored.seek(index).map(Target::Stored);
        };
        let place = self.left.start.checked_add(live)?;
        self.left.contains(&place).then_some(Target::Live {
            rows: self.live,
            place,
            width: self.stored.width(),
        })
    }
}

/// A chosen row, whatever leaves or is printed after the choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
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
    /// Begins to count the height at `width` of all held now; none for the
    /// alternate buffer, while lines set aside by a wipe wait for the
    /// frame's close, which numbers the lines anew, or when the rows no
    /// longer fit in the count.
    pub(crate) fn exact_height(&self, width: usize) -> Option<ExactHeight> {
        let store = self.store.as_ref().filter(|store| !store.has_pending())?;
        let live = self.live_rows()?;
        Some(ExactHeight {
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
    pub(crate) fn target_row(&self, target: &mut Target) -> TargetRow {
        let Some(store) = &self.store else {
            return TargetRow::Unknown;
        };
        match target {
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
