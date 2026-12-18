//! Which held lines changed since the caller last asked.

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
