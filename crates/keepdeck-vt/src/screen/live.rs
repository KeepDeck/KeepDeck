//! The rows of the main buffer's ring as they stood at one moment, while
//! output sends them into the history and eviction takes them from there:
//! each has a place in the one sequence of rows that ever left the ring's
//! start, whatever lines they join into and whatever width those are laid
//! out at later. A place stays while the buffer keeps its geometry: a
//! resize, ED3 and RIS move rows otherwise, and take a new start.

use std::ops::Range;

use super::Screen;
use crate::lines::{Need, Uneven};
use crate::{LineNo, RowId};

/// The rows that have left the ring's start.
pub(super) struct Departed {
    /// How many, by whatever way: none once the count no longer fits, as a
    /// place counted from it would be another row's.
    rows: Option<u64>,
    /// The lines that left since the last resize and count other rows in the
    /// history than they took here, in order. Only lines a taller screen
    /// took are ever among them, so they are no more than the rows it had.
    uneven: Vec<Uneven>,
}

impl Departed {
    pub(super) fn new() -> Self {
        Self {
            rows: Some(0),
            uneven: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, rows: usize) {
        self.rows = self.rows.and_then(|count| count.checked_add(rows as u64));
    }

    /// `line` left and is the newest of the history.
    pub(super) fn note(&mut self, line: Uneven) {
        if line.rows != line.counted {
            self.uneven.push(line);
        }
    }

    pub(super) fn uneven(&self) -> &[Uneven] {
        &self.uneven
    }

    /// The places take a new start: which lines the history holds, or their
    /// numbers, are no longer what they were.
    pub(super) fn forget_lines(&mut self) {
        self.uneven.clear();
    }
}

/// The rows the ring held when a walk over the history started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LiveRows {
    /// The ring's first line then: the history held the lines below it.
    until: LineNo,
    /// The places of its rows, those above the screen too.
    start: u64,
    end: u64,
}

impl LiveRows {
    pub(crate) fn until(&self) -> LineNo {
        self.until
    }
}

/// What is still held of the rows a ring held once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LiveLeft {
    /// The places of those held: the last of them, as the oldest leave.
    Held(Range<u64>),
    /// All of them left.
    Lost,
    /// The rows that departed cannot tell.
    Unknown,
}

/// Where a row chosen by the exact height is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetRow {
    /// Here, at the width of its count.
    Found(RowId),
    /// Load this record and look again.
    Need(Need),
    /// The row itself left.
    Lost,
    /// What is counted cannot tell: never a row in its place.
    Unknown,
}

impl Screen {
    /// The ring's rows now; none for the alternate buffer, which keeps no
    /// history, or when their places no longer fit in the count.
    pub(crate) fn live_rows(&self) -> Option<LiveRows> {
        self.store.as_ref()?;
        let start = self.departed.rows?;
        Some(LiveRows {
            until: LineNo(self.base),
            start,
            end: start.checked_add(self.ring.lines.len() as u64)?,
        })
    }

    /// The place of the row of ring line `line` that holds its cell `cell`,
    /// its last for a cell past its end, among the rows `live` just taken.
    pub(super) fn live_place(&self, live: &LiveRows, line: LineNo, cell: u32) -> u64 {
        let upto = self
            .ring_ids()
            .take_while(|&(id, start)| (id.line, start) <= (line, cell))
            .count() as u64;
        live.start + upto.saturating_sub(1)
    }

    /// What is held now of the rows `live`, without those printed since.
    pub(crate) fn live_left(&self, live: &LiveRows) -> LiveLeft {
        let Some(store) = &self.store else {
            return LiveLeft::Unknown;
        };
        let start = if store.first().is_some_and(|first| first < live.until.0) {
            // Lines older than all of them are held: none of them left.
            Some(live.start)
        } else {
            // Every stored line left the ring since, so the rows they took
            // there are the last to have departed.
            self.departed
                .rows
                .zip(store.arrived_rows(self.departed.uneven()))
                .and_then(|(departed, arrived)| departed.checked_sub(arrived))
                .filter(|&start| start >= live.start)
        };
        match start {
            Some(start) if start < live.end => LiveLeft::Held(start..live.end),
            Some(_) => LiveLeft::Lost,
            None => LiveLeft::Unknown,
        }
    }

    /// Where the row at `place` of the rows `live` is now, for a view
    /// `width` wide: on the ring, whose rows every view numbers alike, or in
    /// the history, among the rows its lines took when they left the ring.
    pub(super) fn live_row(&self, live: &LiveRows, place: u64, width: usize) -> TargetRow {
        let left = match self.live_left(live) {
            LiveLeft::Held(left) => left,
            LiveLeft::Lost => return TargetRow::Lost,
            LiveLeft::Unknown => return TargetRow::Unknown,
        };
        if place < left.start {
            return TargetRow::Lost;
        }
        let (Some(store), Some(departed)) = (&self.store, self.departed.rows) else {
            return TargetRow::Unknown;
        };
        let row = match place.checked_sub(departed) {
            Some(at) => usize::try_from(at)
                .ok()
                .and_then(|at| self.ring_ids().nth(at))
                .map(|(id, _)| id),
            // Lines stored before `live` hold none of them.
            None => {
                let (offset, uneven) = (place - left.start, self.departed.uneven());
                match store.arrived_row(live.until, offset, width, uneven) {
                    Ok(row) => row,
                    Err(need) => return TargetRow::Need(need),
                }
            }
        };
        row.map_or(TargetRow::Unknown, TargetRow::Found)
    }
}
