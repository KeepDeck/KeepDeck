//! A board's port to its store (§3), over the base: the machine's reads,
//! writes and deletes, each made for the generation it names, answered in
//! the machine's words. Every refusal of the store is said here, once, as
//! the machine reads it — the one place a store error meets a board.

use std::sync::Arc;

use super::wire;
use crate::domain::machine::{BoardStore, BoardWrite, Deleted, DropFault, LoadFault, Read, ReadFailure, WriteOutcome, WriteRefusal};
use crate::infrastructure::base::{Base, DeleteFault, Fence, Lease};
use crate::infrastructure::store::{Applied, StoreError};

pub struct StorePort {
    base: Base,
    /// The store held open for the board's life; none for a board started
    /// before the boards opened, to forget its project: it is asked for
    /// nothing but its delete.
    lease: Option<Lease>,
    fence: Arc<dyn Fence>,
}

impl StorePort {
    /// The port of a board started with `lease`, held for as long as it
    /// lives — none for one started before the boards opened, to forget its
    /// project. Whether a board may start without one is its starter's to
    /// say, from the base's own answer.
    pub fn new(base: &Base, lease: Option<Lease>, fence: Arc<dyn Fence>) -> StorePort {
        StorePort { base: base.clone(), lease, fence }
    }

    fn lease(&self) -> Result<&Lease, StoreError> {
        self.lease.as_ref().ok_or(StoreError::Off)
    }
}

impl BoardStore for StorePort {
    fn load(&self, project: &str, generation: u64) -> Read {
        match self.lease().and_then(|lease| lease.load(project, generation)) {
            Ok(None) => Read::Nothing,
            Ok(Some(stored)) => match wire::loaded(stored) {
                Ok(board) => Read::Board(Box::new(board)),
                Err(fault) => Read::Unreadable(fault),
            },
            Err(error) => read_refused(error),
        }
    }

    fn write(&self, project: &str, write: &BoardWrite) -> WriteOutcome {
        match self.lease().and_then(|lease| lease.write(self.fence.as_ref(), &wire::change_set(project, write), write.generation, &write.writers)) {
            Ok(Applied::Applied { rev } | Applied::AlreadyApplied { rev }) => WriteOutcome::Applied { store_rev: rev },
            Err(error) => write_refused(error),
        }
    }

    fn delete(&self, project: &str, generation: u64) -> Result<Deleted, DropFault> {
        self.base.delete(project, generation).map_err(|fault| match fault {
            DeleteFault::Stale { generation } => DropFault::Stale { generation },
            // The machine tells no reason apart: the fault is the log's.
            fault @ (DeleteFault::Claim(_) | DeleteFault::Store(_)) => {
                log::warn!("tasks: the rows of the board of {project} were kept: {fault:?}");
                DropFault::Failed
            }
        })
    }

    fn generation(&self) -> u64 {
        self.base.generation()
    }
}

/// A read the store refused, as the machine reads it.
fn read_refused(error: StoreError) -> Read {
    match error {
        StoreError::Stale { generation } => Read::Stale { generation },
        StoreError::Inconsistent { detail, .. } => Read::Unreadable(LoadFault::Inconsistent { detail }),
        StoreError::Busy => failed(ReadFailure::Busy),
        StoreError::DiskFull => failed(ReadFailure::DiskFull),
        // The step is the store's diagnostic; a board tells none apart.
        StoreError::Io { detail, .. } => failed(ReadFailure::Io { detail }),
        StoreError::Corrupt { .. } | StoreError::Missing { .. } | StoreError::SchemaTooNew { .. } | StoreError::MigrationFailed { .. } => {
            failed(ReadFailure::Unusable)
        }
        StoreError::Invalid { detail } | StoreError::Constraint { detail } => failed(ReadFailure::Invalid { detail }),
        StoreError::Conflict { .. } | StoreError::Forgotten | StoreError::StaleTeams | StoreError::NotReplaceable | StoreError::NoSuchBackup { .. } | StoreError::Off => {
            failed(ReadFailure::Refused)
        }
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
        StoreError::StaleTeams => WriteOutcome::StaleTeams,
        StoreError::Forgotten => refused(WriteRefusal::Forgotten),
        StoreError::Corrupt { .. } | StoreError::Missing { .. } | StoreError::SchemaTooNew { .. } | StoreError::MigrationFailed { .. } => {
            refused(WriteRefusal::ReadOnly)
        }
        StoreError::Inconsistent { detail, .. } => refused(WriteRefusal::Inconsistent { detail }),
        StoreError::Invalid { detail } => refused(WriteRefusal::Invalid { detail }),
        // A restore's refusals, and a store not held open, which no write
        // meets: malformed if one did, the code itself the diagnostic.
        unmet @ (StoreError::NotReplaceable | StoreError::NoSuchBackup { .. } | StoreError::Off) => refused(WriteRefusal::Invalid { detail: format!("{unmet:?}") }),
    }
}

#[cfg(test)]
mod tests;
