//! The feeder's history-spill path: the VT owner turns a window policy's
//! explicit keep boundary into one write at a time on the packer worker,
//! applies its outcome to VT exactly once, and initiates one removal for a
//! record when its last held fragment leaves. It never chooses a window,
//! schedule, or automatic spill trigger; only a caller's request starts it.

use std::collections::BTreeMap;
use std::io;

use keepdeck_vt::{Finished, Reserve, SpillOutcome};

use super::{Feeder, Flow, Inbound};
use crate::domain::packing::{Kind, Priority as WaitPriority};
use crate::infrastructure::packer::{
    SpillRemoveResult, SpillWriteOutcome, SpillWriteResult,
};
use crate::infrastructure::spill_file::{Error, Removal, WriteError};

type RecordKey = (u64, u64, u64);

fn reserve_key(reserve: Reserve) -> RecordKey {
    (reserve.session, reserve.generation, reserve.id)
}

/// One terminal's spill state: what an explicit keep request is waiting on,
/// and the records that are still actual VT/disk records.
pub(super) struct Spilling {
    next_id: Option<u64>,
    phase: Phase,
    records: BTreeMap<RecordKey, TrackedRecord>,
}

enum Phase {
    Idle,
    WaitingReady(usize),
    WaitingBudget(usize),
    Busy { keep: usize, reserve: Reserve },
    Closed,
    Failed,
}

enum TrackedRecord {
    Stored,
    Removing(RemovalStage),
}

enum RemovalStage {
    /// The first removal command was sent; its result is not known yet.
    Requested,
    /// The first removal command is still unanswered, and a read already
    /// confirmed the record removed.
    RequestedConfirmed,
    /// The first removal command returned Deferred; the last read has not
    /// confirmed removal yet.
    Deferred,
    /// The read confirmed removal; the repeat command that consumes the
    /// worker's one confirmation is in flight.
    Repeating,
}

enum WriteFailure {
    WaitingReady,
    Closed,
    Permanent,
}

impl Spilling {
    pub(super) fn new() -> Self {
        Self {
            next_id: Some(0),
            phase: Phase::Idle,
            records: BTreeMap::new(),
        }
    }

    fn take_id(&mut self) -> Option<u64> {
        let id = self.next_id?;
        self.next_id = id.checked_add(1);
        Some(id)
    }

    fn accepted(&mut self, reserve: Reserve) {
        self.records
            .insert(reserve_key(reserve), TrackedRecord::Stored);
    }

    /// Starts removal tracking for a file written for a job VT rejected as
    /// stale. One command is emitted for this actual file.
    fn rejected_write(&mut self, reserve: Reserve) -> bool {
        let key = reserve_key(reserve);
        if self.records.contains_key(&key) {
            return false;
        }
        self.records
            .insert(key, TrackedRecord::Removing(RemovalStage::Requested));
        true
    }

    /// The record's last held fragment has left; require removal once.
    fn release_last_fragment(&mut self, reserve: Reserve) -> bool {
        let key = reserve_key(reserve);
        let Some(TrackedRecord::Stored) = self.records.get(&key) else {
            return false;
        };
        self.records
            .insert(key, TrackedRecord::Removing(RemovalStage::Requested));
        true
    }

    /// Accounts one deferred-removal confirmation from a read result. Returns
    /// whether the worker's expected repeat removal must be sent now. A
    /// repeated confirmation changes nothing.
    fn confirm_removed(&mut self, reserve: Reserve) -> bool {
        let key = reserve_key(reserve);
        if matches!(self.records.get(&key), Some(TrackedRecord::Stored)) {
            self.records.remove(&key);
            return false;
        }
        let Some(TrackedRecord::Removing(stage)) = self.records.get_mut(&key) else {
            return false;
        };
        match stage {
            RemovalStage::Requested => {
                *stage = RemovalStage::RequestedConfirmed;
                false
            }
            RemovalStage::Deferred => {
                *stage = RemovalStage::Repeating;
                true
            }
            RemovalStage::RequestedConfirmed | RemovalStage::Repeating => false,
        }
    }

    /// Applies one removal-command result. Returns whether the single repeat
    /// command must be sent now.
    fn removal_result(
        &mut self,
        reserve: Reserve,
        outcome: &Result<Removal, Error>,
    ) -> bool {
        let key = reserve_key(reserve);
        match outcome {
            Ok(Removal::Removed) => {
                self.records.remove(&key);
                false
            }
            Ok(Removal::Deferred) => {
                let Some(TrackedRecord::Removing(stage)) = self.records.get_mut(&key) else {
                    return false;
                };
                match stage {
                    RemovalStage::Requested => {
                        *stage = RemovalStage::Deferred;
                        false
                    }
                    RemovalStage::RequestedConfirmed => {
                        *stage = RemovalStage::Repeating;
                        true
                    }
                    RemovalStage::Deferred | RemovalStage::Repeating => false,
                }
            }
            Ok(Removal::NotRequested) | Err(_) => false,
        }
    }
}

impl Feeder {
    fn same_spill_pair(&self, reserve: Reserve) -> bool {
        reserve.session == self.sender.session.0 && reserve.generation == self.sender.generation
    }

    /// One window policy's explicit request: spill packed blocks before the
    /// newest `keep` held lines. The newest request replaces the boundary
    /// still waiting or being processed; closed, failed or in-flight work
    /// keeps its ownership.
    pub(super) fn spill_request(&mut self, keep: usize) -> Flow {
        match &mut self.spilling.phase {
            Phase::Closed | Phase::Failed => return Flow::On,
            Phase::Busy {
                keep: current_keep, ..
            } => {
                *current_keep = keep;
                return Flow::On;
            }
            Phase::Idle | Phase::WaitingReady(_) | Phase::WaitingBudget(_) => {}
        }
        if !self.packer.history_ready() {
            self.spilling.phase = Phase::WaitingReady(keep);
            return Flow::On;
        }
        self.spilling.phase = Phase::Idle;
        self.drive_spill(keep);
        Flow::On
    }

    /// The run path became ready after this terminal's earlier request was
    /// waiting for it.
    pub(super) fn spill_ready(&mut self) -> Flow {
        let Phase::WaitingReady(keep) = &self.spilling.phase else {
            return Flow::On;
        };
        let keep = *keep;
        if !self.packer.history_ready() {
            return Flow::On;
        }
        self.spilling.phase = Phase::Idle;
        self.drive_spill(keep);
        Flow::On
    }

    /// A write-budget wake resumes the one boundary that was waiting for
    /// admission. A late wake for an already answered request changes
    /// nothing.
    pub(super) fn spill_wake(&mut self) -> Flow {
        if !self.packer.is_waiting(self.sender, Kind::Write) {
            return Flow::On;
        }
        let keep = match &self.spilling.phase {
            Phase::WaitingBudget(keep) => *keep,
            _ => {
                self.packer.withdraw(self.sender, Kind::Write);
                return Flow::On;
            }
        };
        self.spilling.phase = Phase::Idle;
        self.drive_spill(keep);
        Flow::On
    }

    /// Takes at most one packed block for the active policy boundary and
    /// hands it to the worker. Wait reasons are recorded as the phase that
    /// the next wake or ready signal resumes.
    fn drive_spill(&mut self, keep: usize) {
        if matches!(
            &self.spilling.phase,
            Phase::Closed | Phase::Failed | Phase::Busy { .. }
        ) {
            return;
        }
        if !self.packer.history_ready() {
            self.spilling.phase = Phase::WaitingReady(keep);
            return;
        }
        if self.screen.is_none() {
            self.withdraw_spill_wait();
            self.spilling.phase = Phase::Idle;
            return;
        }
        let Some(id) = self.spilling.take_id() else {
            self.spilling.phase = Phase::Failed;
            return;
        };
        let reserve = Reserve {
            session: self.sender.session.0,
            generation: self.sender.generation,
            id,
        };
        let outcome = {
            let screen = self.screen.as_mut().expect("screen checked above");
            let packer = &*self.packer;
            let sender = self.sender;
            screen.take_spill_job_with(reserve, keep, |estimate| {
                packer.reserve(sender, Kind::Write, estimate, WaitPriority::Background)
            })
        };
        match outcome {
            SpillOutcome::NoJob => {
                self.withdraw_spill_wait();
                self.spilling.phase = Phase::Idle;
            }
            SpillOutcome::Waiting => {
                self.spilling.phase = Phase::WaitingBudget(keep);
            }
            SpillOutcome::Issued { job, token } => {
                self.spilling.phase = Phase::Busy { keep, reserve };
                let inbox = self.inbox.clone();
                let sent = self.packer.write_spill(job, token, move |result| {
                    let _ = inbox.send(Inbound::SpillWritten(result));
                });
                if !sent {
                    self.spilling.phase = Phase::Closed;
                }
            }
        }
    }

    fn withdraw_spill_wait(&mut self) {
        if self.packer.is_waiting(self.sender, Kind::Write) {
            self.packer.withdraw(self.sender, Kind::Write);
        }
    }

    /// Applies one worker write result to VT and the current attempt. Every
    /// outcome frees the VT cell (or completes it) and drops the reservation;
    /// a new pass continues only for accepted, refused or stale writes.
    pub(super) fn spill_written(&mut self, result: SpillWriteResult) -> Flow {
        let SpillWriteResult {
            sender,
            job,
            outcome,
            reservation,
        } = result;
        let reserve = job.reserve();
        let active = if sender == self.sender && self.same_spill_pair(reserve) {
            match &self.spilling.phase {
                Phase::Busy {
                    keep,
                    reserve: active,
                } if *active == reserve => Some(*keep),
                _ => None,
            }
        } else {
            None
        };
        let Some(keep) = active else {
            drop(reservation);
            return Flow::On;
        };
        let mut continue_with = None;
        let mut remove_stale = false;
        match outcome {
            SpillWriteOutcome::Written(receipt) => {
                let status = match &mut self.screen {
                    Some(screen) => screen.finish_spill(receipt),
                    None => Finished::Stale,
                };
                if status == Finished::Accepted {
                    self.spilling.accepted(reserve);
                } else {
                    remove_stale = true;
                }
                continue_with = Some(keep);
            }
            SpillWriteOutcome::Refused(refusal) => {
                if let Some(screen) = &mut self.screen {
                    let _ = screen.refuse_spill(refusal);
                }
                continue_with = Some(keep);
            }
            SpillWriteOutcome::Failed(error) => {
                if let Some(screen) = &mut self.screen {
                    let _ = screen.cancel_spill(job);
                }
                self.spilling.phase = match write_failure(self.packer.history_ready(), &error) {
                    WriteFailure::WaitingReady => Phase::WaitingReady(keep),
                    WriteFailure::Closed => Phase::Closed,
                    WriteFailure::Permanent => Phase::Failed,
                };
            }
            SpillWriteOutcome::Panicked => {
                if let Some(screen) = &mut self.screen {
                    let _ = screen.cancel_spill(job);
                }
                // Free both owned resources, stop this request, and leave the
                // source available for a later explicit policy request.
                self.spilling.phase = Phase::Idle;
            }
        }
        drop(reservation);
        if remove_stale && self.spilling.rejected_write(reserve) {
            self.send_removal(reserve);
        }
        if let Some(keep) = continue_with {
            self.spilling.phase = Phase::Idle;
            self.drive_spill(keep);
        }
        Flow::On
    }

    /// Applies one removal command result. A Deferred result waits for the
    /// last read's confirmation; that confirmation sends one repeat so the
    /// worker's temporary confirmation marker is consumed by its Reserve.
    pub(super) fn spill_removed(&mut self, result: SpillRemoveResult) -> Flow {
        let SpillRemoveResult {
            sender,
            reserve,
            outcome,
        } = result;
        if sender != self.sender || !self.same_spill_pair(reserve) {
            return Flow::On;
        }
        if self.spilling.removal_result(reserve, &outcome) {
            self.send_removal(reserve);
        }
        Flow::On
    }

    /// Accounts the removal outcome carried by every read result exactly once
    /// before any frame or retry decision, keyed by the full Reserve so an
    /// old generation cannot touch a newer one.
    pub(super) fn account_read_removal(
        &mut self,
        reserve: Reserve,
        removal: Result<Removal, Error>,
    ) {
        if !matches!(removal, Ok(Removal::Removed)) || !self.same_spill_pair(reserve) {
            return;
        }
        if self.spilling.confirm_removed(reserve) {
            self.send_removal(reserve);
        }
    }

    /// Initiates one removal command for a record's last held fragment.
    /// Duplicate or unknown notifications do not emit a second command.
    pub(super) fn drain_released(&mut self) {
        let released = match &mut self.screen {
            Some(screen) => screen.take_released_records(),
            None => return,
        };
        for reserve in released {
            if self.same_spill_pair(reserve) && self.spilling.release_last_fragment(reserve) {
                self.send_removal(reserve);
            }
        }
    }

    fn send_removal(&mut self, reserve: Reserve) {
        let inbox = self.inbox.clone();
        let _ = self.packer.remove_spill(reserve, move |result| {
            let _ = inbox.send(Inbound::SpillRemoved(result));
        });
    }
}

fn write_failure(ready: bool, error: &WriteError) -> WriteFailure {
    match error {
        WriteError::Closed => WriteFailure::Closed,
        WriteError::Refused(Error::Io(error))
            if error.kind() == io::ErrorKind::NotConnected && !ready =>
        {
            WriteFailure::WaitingReady
        }
        _ => WriteFailure::Permanent,
    }
}
