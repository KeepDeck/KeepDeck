//! The feeder's history-spill path: the VT owner translates window and I/O
//! facts into events for the pure spill-write state machine, executes its
//! effects against VT, the worker and the budget, and separately keeps the
//! file accounting for accepted and rejected records. It never chooses a
//! window, schedule, or automatic spill trigger.

use std::collections::{BTreeMap, VecDeque};
use std::io;

use keepdeck_fsm::Next;
use keepdeck_vt::{Finished, Receipt, Refusal, Reserve, SpillJob, SpillOutcome};

use super::{Feeder, Flow, Inbound};
use crate::domain::packing::{Kind, Priority as WaitPriority};
use crate::domain::spilling::{self, AttemptId, Effect, Event, WriteFailure, Spilling};
use crate::infrastructure::packer::{
    Reserved, SpillRemoveResult, SpillWriteOutcome, SpillWriteResult,
};
use crate::infrastructure::spill_file::{Error, Removal, WriteError};

type RecordKey = (u64, u64, u64);

fn reserve_key(reserve: Reserve) -> RecordKey {
    (reserve.session, reserve.generation, reserve.id)
}

/// File-side accounting for actual records, kept apart from the write-phase
/// machine until the removal rules move to the domain.
pub(super) struct SpillFiles {
    records: BTreeMap<RecordKey, TrackedRecord>,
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

impl SpillFiles {
    pub(super) fn new() -> Self {
        Self {
            records: BTreeMap::new(),
        }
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

/// The owned worker outcome of one active write, consumed by its effects.
#[derive(Default)]
struct Settlement {
    reserve: Option<Reserve>,
    receipt: Option<Receipt>,
    refusal: Option<Refusal>,
    job: Option<SpillJob>,
    reservation: Option<Reserved>,
}

impl Feeder {
    fn same_spill_pair(&self, reserve: Reserve) -> bool {
        reserve.session == self.sender.session.0 && reserve.generation == self.sender.generation
    }

    /// Translates one explicit policy depth fact (and the current readiness
    /// fact) into the domain machine and executes its effects.
    pub(super) fn spill_request(&mut self, keep: usize) -> Flow {
        let ready = self.packer.history_ready();
        self.spill_event(Event::DepthChanged { keep, ready })
    }

    /// A new run-path readiness fact arrived. A stale Ready after the path
    /// was not actually ready changes nothing.
    pub(super) fn spill_ready(&mut self) -> Flow {
        if !self.packer.history_ready() {
            return Flow::On;
        }
        self.spill_event(Event::Ready)
    }

    /// A write-budget wake resumes the one waiting boundary. The guard is the
    /// budget's own fact that a write request is still waiting; late wakes
    /// never create another reservation.
    pub(super) fn spill_wake(&mut self) -> Flow {
        if !self.packer.is_waiting(self.sender, Kind::Write) {
            return Flow::On;
        }
        self.spill_event(Event::BudgetWake)
    }

    /// Feeds one fact directly to the pure phase machine, for sources (such
    /// as confirmed space release or cleanup) that are not wired yet.
    pub(super) fn spill_event(&mut self, event: Event) -> Flow {
        self.apply_spill_outcome(event, Settlement::default());
        Flow::On
    }

    /// Applies one machine decision and executes its effects in order. Every
    /// effect works only on the settlement of the active attempt, so a stale
    /// or foreign result cannot touch the current VT cell or reservation.
    /// Synchronous take outcomes are queued back into the same loop rather
    /// than recursing per skipped block.
    fn apply_spill_outcome(&mut self, event: Event, settlement: Settlement) {
        let mut pending = VecDeque::from([(event, settlement)]);
        while let Some((event, mut settlement)) = pending.pop_front() {
            let Next { state, effects } = spilling::update(&self.spilling, event);
            if let Some(state) = state {
                self.spilling = state;
            }
            for effect in effects {
                match effect {
                    Effect::Take { attempt, keep } => {
                        drop(settlement.reservation.take());
                        drop(settlement.receipt.take());
                        drop(settlement.refusal.take());
                        drop(settlement.job.take());
                        if let Some((next, next_settlement)) =
                            self.issue_spill_attempt(attempt, keep)
                        {
                            pending.push_back((next, next_settlement));
                        }
                    }
                    Effect::Finish { attempt } => {
                        if settlement
                            .reserve
                            .is_some_and(|reserve| AttemptId(reserve.id) == attempt)
                        {
                            if let Some(receipt) = settlement.receipt.take() {
                                self.finish_spill(receipt, settlement.reserve);
                            }
                        }
                    }
                    Effect::Refuse { attempt } => {
                        if settlement
                            .reserve
                            .is_some_and(|reserve| AttemptId(reserve.id) == attempt)
                        {
                            if let Some(refusal) = settlement.refusal.take() {
                                if let Some(screen) = &mut self.screen {
                                    let _ = screen.refuse_spill(refusal);
                                }
                            }
                        }
                    }
                    Effect::Cancel { attempt } => {
                        if settlement
                            .reserve
                            .is_some_and(|reserve| AttemptId(reserve.id) == attempt)
                        {
                            if let Some(job) = settlement.job.take() {
                                if let Some(screen) = &mut self.screen {
                                    let _ = screen.cancel_spill(job);
                                }
                            }
                        }
                    }
                    Effect::Withdraw => self.withdraw_spill_wait(),
                }
            }
        }
    }

    /// Executes one `Take` decision. The target Reserve carries the feeder's
    /// exact session/generation and the attempt id minted by the machine.
    /// A synchronous result is returned as the next event for the executor's
    /// loop; an issued job or a closed submit completes asynchronously.
    fn issue_spill_attempt(
        &mut self,
        attempt: AttemptId,
        keep: usize,
    ) -> Option<(Event, Settlement)> {
        if self.screen.is_none() {
            return Some((Event::NoJob { attempt }, Settlement::default()));
        }
        let reserve = Reserve {
            session: self.sender.session.0,
            generation: self.sender.generation,
            id: attempt.0,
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
            SpillOutcome::NoJob => Some((Event::NoJob { attempt }, Settlement::default())),
            SpillOutcome::Waiting => Some((
                Event::BudgetWaiting { attempt },
                Settlement::default(),
            )),
            SpillOutcome::Issued { job, token } => {
                let inbox = self.inbox.clone();
                let sent = self.packer.write_spill(job, token, move |result| {
                    let _ = inbox.send(Inbound::SpillWritten(result));
                });
                if sent {
                    None
                } else {
                    Some((Event::Closed, Settlement::default()))
                }
            }
            SpillOutcome::Refused(refusal) => {
                let settlement = Settlement {
                    reserve: Some(reserve),
                    receipt: None,
                    refusal: Some(refusal),
                    job: None,
                    reservation: None,
                };
                Some((Event::Refused { attempt }, settlement))
            }
        }
    }

    fn withdraw_spill_wait(&mut self) {
        if self.packer.is_waiting(self.sender, Kind::Write) {
            self.packer.withdraw(self.sender, Kind::Write);
        }
    }

    fn finish_spill(&mut self, receipt: Receipt, reserve: Option<Reserve>) {
        let status = match &mut self.screen {
            Some(screen) => screen.finish_spill(receipt),
            None => Finished::Stale,
        };
        let Some(reserve) = reserve else {
            return;
        };
        if status == Finished::Accepted {
            self.spill_files.accepted(reserve);
        } else if self.spill_files.rejected_write(reserve) {
            self.send_removal(reserve);
        }
    }

    /// Translates one worker write result into the domain machine's event
    /// and lets it decide whether to finish, refuse, cancel or continue.
    pub(super) fn spill_written(&mut self, result: SpillWriteResult) -> Flow {
        let SpillWriteResult {
            sender,
            job,
            outcome,
            reservation,
        } = result;
        let reserve = job.reserve();
        if sender != self.sender || !self.same_spill_pair(reserve) {
            drop(reservation);
            return Flow::On;
        }
        let attempt = AttemptId(reserve.id);
        let mut settlement = Settlement {
            reserve: Some(reserve),
            receipt: None,
            refusal: None,
            job: Some(job),
            reservation: Some(reservation),
        };
        let event = match outcome {
            SpillWriteOutcome::Written(receipt) => {
                settlement.receipt = Some(receipt);
                Event::Written { attempt }
            }
            SpillWriteOutcome::Refused(refusal) => {
                settlement.refusal = Some(refusal);
                Event::Refused { attempt }
            }
            SpillWriteOutcome::Failed(error) => Event::Failed {
                attempt,
                failure: io_failure(&error),
                ready: self.packer.history_ready(),
            },
            SpillWriteOutcome::Panicked => Event::Failed {
                attempt,
                failure: WriteFailure::Panicked,
                ready: self.packer.history_ready(),
            },
        };
        self.apply_spill_outcome(event, settlement);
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
        if self.spill_files.removal_result(reserve, &outcome) {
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
        if self.spill_files.confirm_removed(reserve) {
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
            if self.same_spill_pair(reserve)
                && self.spill_files.release_last_fragment(reserve)
            {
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

/// Translates the worker's I/O error shape into domain facts; the domain
/// decides whether those facts mean waiting, pause or a closed generation.
fn io_failure(error: &WriteError) -> WriteFailure {
    match error {
        WriteError::Closed => WriteFailure::Closed,
        WriteError::Refused(Error::Io(error))
            if error.kind() == io::ErrorKind::NotConnected =>
        {
            WriteFailure::NotOpen
        }
        _ => WriteFailure::Disk,
    }
}
