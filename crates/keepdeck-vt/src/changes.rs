//! Which held lines changed since the caller last asked.

use crate::LineNo;

/// The lines whose content changed since the last `take_changes`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Changes {
    /// Treat every held line as changed: the screen was resized, switched or
    /// reset.
    pub all: bool,
    /// The changed lines, sorted and unique.
    pub lines: Vec<LineNo>,
}
