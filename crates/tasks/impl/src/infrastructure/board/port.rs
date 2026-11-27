//! A board's port to its store (§3), over the base: the machine's reads,
//! writes and deletes, each made for the generation it names, answered in
//! the machine's words. Every refusal of the store is said here, once, as
//! the machine reads it — the one place a store error meets a board.

use std::sync::Arc;

use super::wire;
use crate::domain::machine::{BoardStore, BoardWrite, Deleted, DropFault, LoadFault, Read, ReadFailure, WriteOutcome, WriteRefusal};
use crate::infrastructure::base::{Base, DeleteFault, Fence, Lease};
use crate::infrastructure::store::{Applied, BoardRev, StoreError};

pub struct StorePort {
    base: Base,
    /// The store held open for the board's life; none for a board started
    /// with the boards off, to forget its workspace.
    lease: Option<Lease>,
    fence: Arc<dyn Fence>,
}

impl StorePort {
    /// The port of a board started with `lease`, held for as long as it
    /// lives — none for one started with the boards off, to forget its
    /// workspace. Whether a board may start without one is its starter's to
    /// say, from the base's own answer.
    pub fn new(base: &Base, lease: Option<Lease>, fence: Arc<dyn Fence>) -> StorePort {
        StorePort { base: base.clone(), lease, fence }
    }
}

impl BoardStore for StorePort {
    fn load(&self, ws: &str, generation: u64) -> Read {
        let Some(lease) = &self.lease else { return Read::Off };
        match lease.load(ws, generation) {
            Ok(None) => Read::Nothing,
            Ok(Some(stored)) => match wire::loaded(stored) {
                Ok(board) => Read::Board(Box::new(board)),
                Err(fault) => Read::Unreadable(fault),
            },
            Err(error) => read_refused(error),
        }
    }

    fn write(&self, ws: &str, write: &BoardWrite) -> WriteOutcome {
        let Some(lease) = &self.lease else { return WriteOutcome::Refused(WriteRefusal::Off) };
        match lease.write(self.fence.as_ref(), &wire::change_set(ws, write), write.generation) {
            Ok(Applied::Applied { revs } | Applied::AlreadyApplied { revs }) => WriteOutcome::Applied { store_rev: rev_of(&revs, &write.board) },
            Err(error) => write_refused(error),
        }
    }

    fn delete(&self, ws: &str, generation: u64) -> Result<Deleted, DropFault> {
        self.base.delete(ws, generation).map_err(|fault| match fault {
            DeleteFault::Stale { generation } => DropFault::Stale { generation },
            // The machine tells no reason apart: the fault is the log's.
            fault @ (DeleteFault::Claim(_) | DeleteFault::Closing | DeleteFault::Store(_)) => {
                log::warn!("tasks: the rows of the board of {ws} were kept: {fault:?}");
                DropFault::Failed
            }
        })
    }

    fn generation(&self) -> u64 {
        self.base.generation()
    }
}

/// The board's revision a write landed at.
fn rev_of(revs: &[BoardRev], board: &str) -> i64 {
    revs.iter().find(|rev| rev.board == board).or(revs.first()).map_or(0, |rev| rev.rev)
}

/// A read the store refused, as the machine reads it.
fn read_refused(error: StoreError) -> Read {
    match error {
        StoreError::Stale { generation } => Read::Stale { generation },
        StoreError::Off => Read::Off,
        StoreError::Inconsistent { detail, .. } => Read::Unreadable(LoadFault::Inconsistent { detail }),
        StoreError::Busy => failed(ReadFailure::Busy),
        StoreError::DiskFull => failed(ReadFailure::DiskFull),
        // The step is the store's diagnostic; a board tells none apart.
        StoreError::Io { detail, .. } => failed(ReadFailure::Io { detail }),
        StoreError::Corrupt { .. } | StoreError::Missing { .. } | StoreError::SchemaTooNew { .. } | StoreError::MigrationFailed { .. } => {
            failed(ReadFailure::Unusable)
        }
        StoreError::Invalid { detail } | StoreError::Constraint { detail } => failed(ReadFailure::Invalid { detail }),
        StoreError::Conflict { .. } | StoreError::Forgotten | StoreError::NotReplaceable | StoreError::NoSuchBackup { .. } => failed(ReadFailure::Refused),
    }
}

/// A read the store could not make now, for `cause`.
fn failed(cause: ReadFailure) -> Read {
    Read::Unreadable(LoadFault::Failed { cause })
}

/// A write the store refused, as the machine reads it (D2): whose write
/// landed is the receipt's to tell; a call for another file is stale; a
/// store that takes no write now is read-only, its facts saying why.
fn write_refused(error: StoreError) -> WriteOutcome {
    let refused = WriteOutcome::Refused;
    match error {
        StoreError::Conflict { .. } | StoreError::Constraint { .. } => WriteOutcome::Conflict,
        StoreError::Stale { generation } => WriteOutcome::Stale { generation },
        StoreError::Busy => refused(WriteRefusal::Busy),
        StoreError::DiskFull => refused(WriteRefusal::DiskFull),
        StoreError::Io { detail, .. } => refused(WriteRefusal::Io { detail }),
        StoreError::Forgotten => refused(WriteRefusal::Forgotten),
        StoreError::Off => refused(WriteRefusal::Off),
        StoreError::Corrupt { .. } | StoreError::Missing { .. } | StoreError::SchemaTooNew { .. } | StoreError::MigrationFailed { .. } => {
            refused(WriteRefusal::ReadOnly)
        }
        StoreError::Inconsistent { detail, .. } => refused(WriteRefusal::Inconsistent { detail }),
        StoreError::Invalid { detail } => refused(WriteRefusal::Invalid { detail }),
        // A restore's refusals, which no write meets: malformed if one did,
        // the code itself the diagnostic.
        restore @ (StoreError::NotReplaceable | StoreError::NoSuchBackup { .. }) => refused(WriteRefusal::Invalid { detail: format!("{restore:?}") }),
    }
}

#[cfg(test)]
mod tests;
