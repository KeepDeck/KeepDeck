//! The frame a view last put on screen, kept whole with what it was made
//! from. It is apart from the frame the view is making next: a new target
//! leaves it, and only the next frame shown takes its place.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use keepdeck_vt::{Colors, LineNo, RowId, Toward};

use super::seating::{Seat, Stamp};
use super::Attempt;
use crate::domain::display::{Drawn, FrameSource};
use crate::domain::frame::area::row_holding;
use crate::domain::frame::shown::{Measured, Painted, RowSource};
use crate::domain::frame::{shown_at, Frame, TextPoint};
use crate::domain::search::{Needle, Tints};

/// What a frame is made from, owned: the screen it was read on is let go.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Origin {
    pub seat: Seat,
    pub measured: Measured,
    /// How many of its first rows are the history's. The live screen's come
    /// after them, and may change under the same ids.
    pub history: usize,
    /// The text those show; none without any.
    pub text: Option<Range<TextPoint>>,
    /// The screen's colours its cells are resolved in. The theme's own stay
    /// the same for as long as the terminal does.
    pub colors: Colors,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Published {
    /// The very frame on screen.
    frame: Arc<Frame>,
    source: FrameSource,
    origin: Origin,
    /// What it is tinted for; none without a search.
    needle: Option<Needle>,
    /// The hits on its history rows, as far as they are found: a line of the
    /// live screen may read otherwise by the next frame.
    tints: Option<Tints>,
}

impl Published {
    /// `frame` as it was shown, made from `source`, tinted for `needle`, with
    /// the `tints` of its history rows.
    pub(crate) fn new(
        frame: Arc<Frame>,
        source: FrameSource,
        origin: Origin,
        needle: Option<Needle>,
        tints: Option<Tints>,
    ) -> Self {
        Self {
            frame,
            source,
            origin,
            needle,
            tints,
        }
    }

    pub(super) fn needle(&self) -> Option<&Needle> {
        self.needle.as_ref()
    }

    pub(super) fn tints(&self) -> Option<&Tints> {
        self.tints.as_ref()
    }

    /// Whether the hits of `needle` on its history rows are all found, but
    /// for those passed over: nothing is to be read for them.
    pub(super) fn tinted(&self, needle: &Needle) -> bool {
        self.origin.text.as_ref().is_none_or(|text| {
            let tints = self.tints.as_ref();
            tints.is_some_and(|tints| tints.covers(needle, text))
        })
    }

    /// Whether its history rows are still held, and read the same, on a
    /// screen stamped `now` with these `colors`.
    pub(super) fn stands(&self, now: &Stamp, colors: &Colors) -> bool {
        let oldest = self.origin.measured.oldest();
        self.origin.seat.stamp.keeps(now, oldest) && self.origin.colors == *colors
    }

    pub(crate) fn origin(&self) -> &Origin {
        &self.origin
    }

    /// Whether it was seated under `attempt`, on the screen of `revision`.
    pub(super) fn is_of(&self, attempt: Attempt, revision: u64) -> bool {
        self.origin.seat.seated.attempt == attempt && self.source.revision == revision
    }

    /// The first line past it `toward` older or newer ones: the one it
    /// shows last that way when it does not show all of it, else the next,
    /// held or not. None past the live screen, which it shows some of.
    pub(super) fn beyond(&self, toward: Toward) -> Option<LineNo> {
        let rows = &self.frame.rows;
        match toward {
            Toward::Older => {
                let top = rows.first()?;
                if top.start > 0 {
                    Some(top.id.line)
                } else {
                    top.id.line.0.checked_sub(1).map(LineNo)
                }
            }
            Toward::Newer => {
                let last = rows.last().filter(|_| rows.len() == self.origin.history)?;
                if last.end.is_some() {
                    Some(last.id.line)
                } else {
                    last.id.line.0.checked_add(1).map(LineNo)
                }
            }
        }
    }

    /// The history row of it that holds `point`, if it shows that row.
    pub(super) fn row_holding(&self, point: TextPoint) -> Option<RowId> {
        let history = &self.frame.rows[..self.origin.history];
        let rows: Vec<_> = history.iter().map(RowSource::Painted).collect();
        row_holding(&rows, point).map(|row| row.id)
    }

    /// The row `by` rows below `row` as far as its history rows tell: the
    /// last of them on the way there, and the rows left to go from it. `row`
    /// itself, with all of them left, when it is not one of those.
    pub(super) fn below(&self, row: RowId, by: i64) -> (RowId, i64) {
        let history = &self.frame.rows[..self.origin.history];
        let Ok(at) = history.binary_search_by_key(&row, |row| row.id) else {
            return (row, by);
        };
        let shown = by.clamp(0, (history.len() - 1 - at) as i64);
        (history[at + shown as usize].id, by - shown)
    }

    /// What it shows at `at`, as a draw of it then tells it.
    pub(super) fn shown_at(&self, at: Duration) -> Drawn {
        Drawn {
            frame: shown_at(&self.frame, at),
            source: self.source,
        }
    }

    /// Its rows, for the next frame to take the history's from.
    pub(crate) fn painted(&self) -> Painted<'_> {
        Painted {
            rows: &self.frame.rows,
            history: self.origin.history,
        }
    }
}
