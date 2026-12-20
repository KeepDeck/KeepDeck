//! The frame a view last put on screen, kept whole with what it was made
//! from. It is apart from the frame the view is making next: a new target
//! leaves it, and only the next frame shown takes its place.

use std::sync::Arc;

use keepdeck_vt::Colors;

use super::seating::{Seat, Stamp};
use crate::domain::frame::shown::Measured;
use crate::domain::frame::{Frame, TextPoint};
use crate::domain::search::{Hit, Needle};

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
    /// Where each of its rows starts in its line, in cells.
    starts: Vec<u32>,
    origin: Origin,
    matches: Option<Matches>,
}

impl Published {
    /// `frame` as it was shown, with the `hits` of `needle` on its lines. Of
    /// them it keeps those on its history rows: a line of the live screen
    /// may read otherwise by the next frame.
    pub(crate) fn new(
        frame: Arc<Frame>,
        starts: Vec<u32>,
        origin: Origin,
        found: Option<(Needle, Vec<Hit>)>,
    ) -> Self {
        let matches = found.map(|(needle, mut hits)| {
            let covered = covered(&frame, &starts, origin.history);
            hits.retain(|hit| covered.is_some_and(|(from, to)| hit.crosses(from, to)));
            Matches { needle, hits }
        });
        Self {
            frame,
            starts,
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
}

/// The text the first `history` rows of `frame` show, the end not included.
fn covered(frame: &Frame, starts: &[u32], history: usize) -> Option<(TextPoint, TextPoint)> {
    let last = history.checked_sub(1)?;
    let point = |index: usize| {
        Some(TextPoint {
            line: frame.rows.get(index)?.id.line,
            col: *starts.get(index)?,
        })
    };
    let mut end = point(last)?;
    end.col = end.col.saturating_add(frame.rows[last].cells.len() as u32);
    Some((point(0)?, end))
}
