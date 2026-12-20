//! The frame a view last put on screen, kept whole with what it was made
//! from. It is apart from the frame the view is making next: a new target
//! leaves it, and only the next frame shown takes its place.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use keepdeck_vt::{Colors, LineNo, RowId, Toward, VtEmulator};

use super::seating::{Seat, Stamp};
use super::Attempt;
use crate::domain::display::{Drawn, FrameSource};
use crate::domain::frame::area::row_holding;
use crate::domain::frame::shown::{Measured, Painted, RowSource};
use crate::domain::frame::{shown_at, text_of, Frame, TextPoint};
use crate::domain::search::{Found, Hit, Needle};

/// What a frame is made from, owned: the screen it was read on is let go.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Origin {
    pub seat: Seat,
    pub measured: Measured,
    /// How many of its first rows are the history's. The live screen's come
    /// after them, and may change under the same ids.
    pub history: usize,
    /// The screen's colours its cells are resolved in. The theme's own stay
    /// the same for as long as the terminal does.
    pub colors: Colors,
}

/// A search's hits that reach a frame's history rows, each whole, whichever
/// of them the search stands on.
#[derive(Clone, Debug, PartialEq)]
struct Matches {
    needle: Needle,
    hits: Vec<Hit>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Published {
    /// The very frame on screen.
    frame: Arc<Frame>,
    source: FrameSource,
    origin: Origin,
    matches: Option<Matches>,
}

impl Published {
    /// `frame` as it was shown, made from `source`, with the hits of a
    /// needle that reach it. Of them it keeps those on its history rows: a
    /// line of the live screen may read otherwise by the next frame.
    pub(crate) fn new(
        frame: Arc<Frame>,
        source: FrameSource,
        origin: Origin,
        found: Option<(Needle, Vec<Hit>)>,
    ) -> Self {
        let matches = found.map(|(needle, mut hits)| {
            let text = text_of(&frame.rows[..origin.history]);
            hits.retain(|hit| text.as_ref().is_some_and(|text| hit.crosses(text)));
            Matches { needle, hits }
        });
        Self {
            frame,
            source,
            origin,
            matches,
        }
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

/// The hits of `found` that reach `text`, what the rows of a frame show.
/// The rows above line `fresh` — all of them when it is none — were taken
/// from `published`, which knows theirs if they are the same needle's; the
/// rest is read from `screen`.
pub(crate) fn hits(
    screen: &mut VtEmulator,
    found: &Found,
    text: Range<TextPoint>,
    fresh: Option<LineNo>,
    published: Option<&Published>,
) -> Vec<Hit> {
    let known = found
        .needle()
        .zip(published.and_then(|published| published.matches.as_ref()))
        .filter(|(needle, matches)| **needle == matches.needle)
        .map(|(_, matches)| &matches.hits);
    let Some(known) = known else {
        return found.shown(screen, text);
    };
    // A line taken over in part is read whole: the frame on screen knew the
    // hits of the part it showed.
    let split = fresh.map_or(text.end, |line| {
        TextPoint { line, col: 0 }.max(text.start)
    });
    let taken = text.start..split;
    let known = known.iter().filter(|hit| hit.crosses(&taken));
    let mut hits: Vec<Hit> = known.copied().collect();
    hits.extend(found.shown(screen, split..text.end));
    hits
}
