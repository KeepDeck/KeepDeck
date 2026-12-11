//! The names the lifecycle gives and keeps.
//!
//! Workspace and team ids are random tokens, drawn by the door that sends the
//! intent: `update` is pure and cannot draw one, and a counter in the state
//! would hand an id out again after a restart. Pane, operation, permit and
//! attempt numbers are counters in the machine's state that only grow within
//! a launch; the pane and operation counters are seeded at boot above every
//! number the deck and the journal still hold.

use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

// A newtype is its inner value on the wire — serde's own default — so the
// ids below need no attribute for it.

// The PTY feature keys on a pane and an attempt too, so they are the api
// crate's.
pub use keepdeck_lifecycle_api::{AttemptId, PaneId};

/// `ws-` and a random token; older decks hold `ws-N`, which stays valid.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct WorkspaceId(pub String);

/// `team-` and a random token; older decks hold `team-N`, which stays valid.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct TeamId(pub String);

/// One operation of the machine; its journal entry is `op-N.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/", type = "number")]
pub struct OpId(pub u64);

impl fmt::Display for OpId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "op-{}", self.0)
    }
}

/// The exact name of one command to a data owner: its operation and its
/// place among that operation's commands. Two commands of one kind never
/// share it, and a restored operation asks again under the same names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct CommandId {
    pub op: OpId,
    pub index: u32,
}

/// A launch permit: one owner, one target, spent by one admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/", type = "number")]
pub struct PermitId(pub u64);

/// A door waiting for its answer: the door draws it before it sends, and the
/// answer finds it once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AskId(pub u64);

/// A counter that only grows: what mints pane, operation, permit and attempt
/// numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counter(u64);

impl Counter {
    /// A counter whose first number is above every one in `taken`.
    pub fn above(taken: impl IntoIterator<Item = u64>) -> Counter {
        Counter(taken.into_iter().max().map_or(1, |max| max + 1))
    }

    /// The next number, and the counter past it.
    pub fn next(self) -> (u64, Counter) {
        (self.0, Counter(self.0 + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_counter_starts_above_everything_taken_and_only_grows() {
        assert_eq!(Counter::above([]).next().0, 1);
        let counter = Counter::above([4, 9, 2]);
        let (first, counter) = counter.next();
        let (second, _) = counter.next();
        assert_eq!((first, second), (10, 11));
    }
}
