//! The feeder's history-spill path: the VT owner translates window,
//! record, confirmation and I/O facts into events for the pure spill state
//! machine, executes its effects against VT, the worker and the budget, and
//! performs the worker removal commands the machine decides. It never chooses
//! a window, schedule, or automatic spill trigger.

use std::collections::VecDeque;
use std::io;
use std::time::Instant;

use keepdeck_fsm::Next;
use keepdeck_vt::{Finished, Receipt, Refusal, Reserve, SpillJob, SpillOutcome};

use super::{Feeder, Flow, Inbound};
use crate::domain::packing::{Kind, Priority as WaitPriority};
use crate::domain::spilling::{
    self, AttemptId, Effect, Event, Phase, RemovalOutcome, Spilling, Stop, WriteFailure,
};
use crate::infrastructure::packer::{
    Reserved, SpillRemoveResult, SpillWriteOutcome, SpillWriteResult,
};
use crate::infrastructure::spill_file::{Error, Removal, WriteError};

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
    /// fact) into the domain machine and executes its effects. With the
    /// window policy enabled, the same internal message only marks a depth
    /// event for coalesced policy evaluation; the Pane chooses its own
    /// boundary.
    pub(super) fn spill_request(&mut self, keep: usize) -> Flow {
        if self.window_policy_enabled() {
            self.window_facts_changed();
            return Flow::On;
        }
        let ready = self.packer.history_ready();
        self.spill_event(Event::DepthChanged { keep, ready })
    }

    /// A new run-path readiness fact arrived. A stale Ready after the path
    /// was not actually ready changes nothing.
    pub(super) fn spill_ready(&mut self) -> Flow {
        if !self.packer.history_ready() {
            return Flow::On;
        }
        self.spill_event(Event::Ready);
        self.window_facts_changed();
        Flow::On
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

    /// Feeds one fact directly to the pure state machine.
    pub(super) fn spill_event(&mut self, event: Event) -> Flow {
        self.apply_spill_outcome(event, Settlement::default());
        Flow::On
    }

    /// Applies the owner window policy's exact target choice (`Some`) or
    /// its clear (`None`) through the shared spill machine.
    pub(super) fn spill_window_choice(&mut self, target: Option<u64>, keep: usize) {
        let ready = self.packer.history_ready();
        self.apply_spill_outcome(
            Event::WindowChoice {
                target,
                keep,
                ready,
            },
            Settlement::default(),
        );
    }

    /// Applies one machine decision, arms the timers its state owes now, and
    /// executes its effects in order. Every effect works only on the
    /// settlement of the active attempt, so a stale or foreign result cannot
    /// touch the current VT cell or reservation.
    /// Synchronous take and finish outcomes are queued back into the same
    /// loop rather than recursing per skipped block or recorded result.
    fn apply_spill_outcome(&mut self, event: Event, settlement: Settlement) {
        let mut pending = VecDeque::from([(event, settlement)]);
        while let Some((event, mut settlement)) = pending.pop_front() {
            let Next { state, effects } = spilling::update(&self.spilling, event);
            if let Some(state) = state {
                self.spilling = state;
                self.spill_timers
                    .owe(spilling::work(&self.spilling), Instant::now());
            }
            for effect in effects {
                match effect {
                    Effect::Take { attempt, keep } => {
                        drop(settlement.reservation.take());
                        drop(settlement.receipt.take());
                        drop(settlement.refusal.take());
                        drop(settlement.job.take());
                        if let Some((next, next_settlement)) =
                            self.issue_spill_attempt(attempt, keep, None)
                        {
                            pending.push_back((next, next_settlement));
                        }
                    }
                    Effect::TakeTarget {
                        attempt,
                        keep,
                        target,
                    } => {
                        drop(settlement.reservation.take());
                        drop(settlement.receipt.take());
                        drop(settlement.refusal.take());
                        drop(settlement.job.take());
                        if let Some((next, next_settlement)) =
                            self.issue_spill_attempt(attempt, keep, Some(target))
                        {
                            pending.push_back((next, next_settlement));
                        }
                    }
                    Effect::Finish { attempt } => {
                        if let Some(reserve) = settlement.reserve {
                            if AttemptId(reserve.id) == attempt {
                                if let Some(receipt) = settlement.receipt.take() {
                                    let event = self.finish_spill(attempt, receipt, reserve);
                                    pending.push_back((event, Settlement::default()));
                                }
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
                    Effect::Remove { reserve } => {
                        if !self.send_removal(reserve) {
                            let refused = Event::RemovalResult {
                                reserve,
                                outcome: RemovalOutcome::Refused,
                            };
                            pending.push_back((refused, Settlement::default()));
                        }
                    }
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
        target: Option<u64>,
    ) -> Option<(Event, Settlement)> {
        if self.screen.is_none() {
            if let Some(made) = target {
                self.window.clear_write_wait();
                self.window.no_job(made);
            }
            return Some((Event::NoJob { attempt }, Settlement::default()));
        }
        let reserve = Reserve {
            session: self.sender.session.0,
            generation: self.sender.generation,
            id: attempt.0,
        };
        let tail = target.and_then(|_| self.window.current_tail());
        let old_estimate = target.and_then(|made| {
            self.window
                .wait_estimate_for(made, keep, tail)
        });
        let mut estimate_seen = None;
        let outcome = {
            let screen = self.screen.as_mut().expect("screen checked above");
            let packer = &*self.packer;
            let sender = self.sender;
            match target {
                Some(made) => screen.take_spill_job_for_with(
                    reserve,
                    made,
                    keep,
                    |estimate| {
                        estimate_seen = Some(estimate);
                        if old_estimate.is_some_and(|old| old != estimate) {
                            packer.withdraw(sender, Kind::Write);
                        }
                        packer.reserve(sender, Kind::Write, estimate, WaitPriority::Background)
                    },
                ),
                None => screen.take_spill_job_with(reserve, keep, |estimate| {
                    estimate_seen = Some(estimate);
                    packer.reserve(sender, Kind::Write, estimate, WaitPriority::Background)
                }),
            }
        };
        match outcome {
            SpillOutcome::NoJob => {
                if let Some(made) = target {
                    self.window.clear_write_wait();
                    self.window.no_job(made);
                }
                Some((Event::NoJob { attempt }, Settlement::default()))
            }
            SpillOutcome::Waiting => {
                if let Some(made) = target {
                    match estimate_seen {
                        Some(estimate) => {
                            self.window.remember_wait(made, keep, tail, estimate);
                        }
                        None => self.window.clear_write_wait(),
                    }
                }
                Some((
                    Event::BudgetWaiting { attempt },
                    Settlement::default(),
                ))
            }
            SpillOutcome::Issued { job, token } => {
                if target.is_some() {
                    self.window.clear_write_wait();
                }
                let (written, freed) = (self.inbox.clone(), self.inbox.clone());
                let sent = self.packer.write_spill(
                    job,
                    token,
                    move |result| {
                        let _ = written.send(Inbound::SpillWritten(result));
                    },
                    move || {
                        let _ = freed.send(Inbound::RoomFreed);
                    },
                );
                if sent {
                    None
                } else {
                    Some((Event::Closed, Settlement::default()))
                }
            }
            SpillOutcome::Refused(refusal) => {
                if target.is_some() {
                    self.window.clear_write_wait();
                    if self.packer.is_waiting(self.sender, Kind::Write) {
                        self.packer.withdraw(self.sender, Kind::Write);
                    }
                }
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

    /// Applies the receipt to VT and reports the VT result; the domain then
    /// decides whether to keep the record or remove a rejected file.
    fn finish_spill(
        &mut self,
        attempt: AttemptId,
        receipt: Receipt,
        reserve: Reserve,
    ) -> Event {
        let status = match &mut self.screen {
            Some(screen) => screen.finish_spill(receipt),
            None => Finished::Stale,
        };
        Event::Finished {
            attempt,
            reserve,
            accepted: status == Finished::Accepted,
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
                failure: WriteFailure::Stopped(Stop::Failed),
                ready: self.packer.history_ready(),
            },
        };
        self.apply_spill_outcome(event, settlement);
        self.window_facts_changed();
        Flow::On
    }

    /// Applies one removal command result through the common confirmation
    /// path; a confirmed removal may release space and resume a paused write.
    pub(super) fn spill_removed(&mut self, result: SpillRemoveResult) -> Flow {
        let SpillRemoveResult {
            sender,
            reserve,
            outcome,
        } = result;
        if sender != self.sender || !self.same_spill_pair(reserve) {
            return Flow::On;
        }
        let outcome = removal_outcome(&outcome);
        if !self.spill_resumed(Event::RemovalResult { reserve, outcome }) {
            self.window_delay_changed();
        }
        Flow::On
    }

    /// Another terminal freed room on the disk: writing paused for want of it
    /// is tried again, with no output to wait for.
    pub(super) fn spill_room_freed(&mut self) -> Flow {
        self.spill_resumed(Event::RoomFreed);
        Flow::On
    }

    /// The program's output came: writing paused for long enough is tried
    /// again.
    pub(super) fn spill_output(&mut self) {
        self.spill_resumed(Event::Output);
    }

    /// Feeds `event` to the machine, and has the window policy look again if
    /// it ended a pause; whether it did.
    fn spill_resumed(&mut self, event: Event) -> bool {
        let paused = matches!(self.spilling.phase(), Phase::Paused { .. });
        self.spill_event(event);
        let resumed = paused && !matches!(self.spilling.phase(), Phase::Paused { .. });
        if resumed {
            self.window_facts_changed();
        }
        resumed
    }

    /// Accounts the removal outcome carried by every read result once before
    /// any frame decision, keyed by the full Reserve so an old generation
    /// cannot touch a newer one.
    pub(super) fn account_read_removal(
        &mut self,
        reserve: Reserve,
        removal: Result<Removal, Error>,
    ) {
        if !self.same_spill_pair(reserve) {
            return;
        }
        let outcome = removal_outcome(&removal);
        if !self.spill_resumed(Event::ReadRemoval { reserve, outcome }) {
            self.window_delay_changed();
        }
    }

    /// Reports each record whose last held fragment left the history: those a
    /// copy has still to read as kept, until it is done with them.
    pub(super) fn drain_released(&mut self) {
        let released = match &mut self.screen {
            Some(screen) => screen.take_released_records(),
            None => return,
        };
        for reserve in released {
            if !self.same_spill_pair(reserve) {
                continue;
            }
            if self.copy_keeps(reserve) {
                self.spill_event(Event::LastFragmentKept { reserve });
            } else {
                self.records_gone([reserve]);
            }
        }
    }

    /// Nothing holds `records` any more; the domain initiates at most one
    /// removal for a stored record.
    pub(super) fn records_gone(&mut self, records: impl IntoIterator<Item = Reserve>) {
        for reserve in records {
            self.spill_event(Event::LastFragmentGone { reserve });
        }
    }

    /// Whether the worker took the command: only then does a result come.
    fn send_removal(&mut self, reserve: Reserve) -> bool {
        let inbox = self.inbox.clone();
        self.packer.remove_spill(reserve, move |result| {
            let _ = inbox.send(Inbound::SpillRemoved(result));
        })
    }
}

/// The worker's removal result as a domain fact. Trying again may help after
/// a disk error, or a panic, told as one; not once the directory is closed,
/// nor for a record it does not have.
fn removal_outcome(outcome: &Result<Removal, Error>) -> RemovalOutcome {
    match outcome {
        Ok(Removal::Removed) => RemovalOutcome::Removed,
        Ok(Removal::Deferred) => RemovalOutcome::Deferred,
        Ok(Removal::NotRequested) => RemovalOutcome::NotRequested,
        Err(Error::Io(error)) if error.kind() != io::ErrorKind::NotConnected => {
            RemovalOutcome::Failed
        }
        Err(_) => RemovalOutcome::Refused,
    }
}

/// Translates the worker's I/O error shape into domain facts; the domain
/// decides whether those facts mean waiting, pause or a closed generation. A
/// disk, or the user's quota on it, that filled up during the write is out of
/// space as one found full before it is, but does not tell how much it lacks.
fn io_failure(error: &WriteError) -> WriteFailure {
    match error {
        WriteError::Closed => WriteFailure::Closed,
        WriteError::Refused(Error::Io(error))
            if error.kind() == io::ErrorKind::NotConnected =>
        {
            WriteFailure::NotOpen
        }
        WriteError::Quota { missing } => {
            WriteFailure::Stopped(Stop::Quota { missing: *missing })
        }
        WriteError::NoSpace { missing } => WriteFailure::Stopped(Stop::NoSpace {
            missing: Some(*missing),
        }),
        WriteError::Refused(Error::Io(error))
        | WriteError::Cleaned(error)
        | WriteError::Leftover { write: error, .. }
            if matches!(
                error.kind(),
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
            ) =>
        {
            WriteFailure::Stopped(Stop::NoSpace { missing: None })
        }
        WriteError::Refused(Error::Record(_) | Error::WrongReserve) => {
            WriteFailure::Stopped(Stop::Refused)
        }
        WriteError::FreeSpace(_)
        | WriteError::Refused(Error::Io(_))
        | WriteError::Cleaned(_)
        | WriteError::Leftover { .. } => WriteFailure::Stopped(Stop::Failed),
    }
}
