//! Which held lines changed since the caller last asked, and which text took
//! other numbers.

use crate::LineNo;

/// The lines whose content changed since the last `take_changes`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Changes {
    /// Treat every held line as changed: this is the first take, the screen
    /// was resized, switched or reset, its lines were numbered anew (a
    /// frame's close matched a reprint), or resolving the trimmed head's rows
    /// shifted the history.
    pub all: bool,
    /// The changed logical lines, sorted and unique: a line with a changed
    /// row, a line stored with one before the take, and, where a row's
    /// `wrapped` flipped, the line above it and every line below it on the
    /// screen, whose numbers moved.
    pub lines: Vec<LineNo>,
}

/// Text that took another place, untouched, as a resize divided a line
/// between the history and the screen or made it whole again: a place is a
/// line and a cell of it. The rest of the line at `from` goes on at `to`, and
/// each line after it stays as far after it as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shift {
    pub from: (LineNo, u32),
    pub to: (LineNo, u32),
}

impl Shift {
    /// Where the text at `place` stands after it.
    pub fn carry(&self, place: (LineNo, u32)) -> (LineNo, u32) {
        let (from, to) = (self.from, self.to);
        if place < from {
            place
        } else if place.0 == from.0 {
            (to.0, place.1 - from.1 + to.1)
        } else {
            (LineNo(place.0 .0 - from.0 .0 + to.0 .0), place.1)
        }
    }

    /// The oldest line whose text it changed: those before it are as they were.
    pub fn oldest(&self) -> LineNo {
        self.from.0.min(self.to.0)
    }
}
