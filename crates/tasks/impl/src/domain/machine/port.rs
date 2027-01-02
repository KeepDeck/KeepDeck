//! What a board needs from its store (§3), in the machine's own words: the
//! machine asks for each as an effect, its handler carries the effect out
//! through this port, and the store's implementation says what happened in
//! these words — never in its own. Every call is made for one file of the
//! store, by its generation, and refused on entry for another (`Stale`):
//! nothing is done then.
//!
//! Each call blocks until the store has answered; the handler runs it off
//! the machine's task.

use crate::domain::diff::BoardDiff;

use super::{Deleted, DropFault, Read, WriteOutcome};

/// One write, as it was frozen: the same on every send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardWrite {
    pub writers: std::collections::BTreeSet<String>,
    /// The request's id: the store answers a second send of it as the
    /// first, and keeps it as the board's receipt.
    pub id: String,
    pub generation: u64,
    /// The store's own id of the board.
    pub board: String,
    /// The store's revision of the board the change was computed against.
    pub expected_rev: i64,
    pub change: BoardDiff,
}

pub trait BoardStore: Send + Sync + 'static {
    /// The project's board as the store holds it under `generation`, with
    /// its receipt.
    fn load(&self, project: &str, generation: u64) -> Read;
    /// `write` to the project's board. A write whose answer could not be
    /// had is `Unknown`: it may have landed.
    fn write(&self, project: &str, write: &BoardWrite) -> WriteOutcome;
    /// Delete the project's board under `generation`: through the live
    /// store, or with none.
    fn delete(&self, project: &str, generation: u64) -> Result<Deleted, DropFault>;
    /// The generation of the store's file, read under the lock a
    /// replacement takes: what makes a delete final. It cannot fail: a board
    /// waits on its answer.
    fn generation(&self) -> u64;
}
