//! The feeder's history-spill path: the VT owner translates window,
//! record, confirmation and I/O facts into events for the pure spill state
//! machine, executes its effects against VT, the worker and the budget, and
//! performs the worker removal commands the machine decides. It never chooses
//! a window, schedule, or automatic spill trigger.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use keepdeck_fsm::Next;
use keepdeck_vt::{
    Finished, LineNo, ProtectedTail, Receipt, Refusal, Reserve, SpillJob, SpillOutcome,
};

use super::{Feeder, Flow, Inbound, Step, WINDOW_ROWS};
use crate::domain::packing::{Kind, Priority as WaitPriority};
use crate::domain::spilling::{
    self, AttemptId, Effect, Event, Phase, RemovalOutcome, Stop, WriteFailure,
};
use crate::infrastructure::packer::{
    Reserved, SpillRemoveResult, SpillWriteOutcome, SpillWriteResult,
};
use crate::domain::copies;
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

    /// Feeds one fact directly to the pure state machine.
    pub(super) fn spill_event(&mut self, event: Event) {
        self.apply_spill_outcome(event, Settlement::default());
    }

    /// Applies the owner window policy's exact target choice, with its
    /// oldest held line and the protected tail it chose by (`Some`), or its
    /// clear (`None`) through the shared spill machine. A clear carries a
    /// line and a tail the machine reads not.
    pub(super) fn spill_window_choice(&mut self, choice: Option<(u64, LineNo, ProtectedTail)>) {
        let ready = self.packer.history_ready();
        let (target, first, tail) = match choice {
            Some((target, first, tail)) => (Some(target), first, tail),
            None => (None, LineNo(0), ProtectedTail::Between { first: None }),
        };
        self.apply_spill_outcome(
            Event::WindowChoice {
                target,
                first,
                tail,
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
    /// Whether VT accepted the record of the attempt it finished; its job and
    /// reservation are let go by then.
    fn apply_spill_outcome(&mut self, event: Event, settlement: Settlement) -> bool {
        let pause = |phase| match phase {
            Phase::Paused { stop, .. } => Some(stop),
            _ => None,
        };
        let before = pause(self.spilling.phase());
        let mut stored = false;
        let mut pending = VecDeque::from([(event, settlement)]);
        while let Some((event, mut settlement)) = pending.pop_front() {
            let Next { state, effects } =
                spilling::update(&self.spilling, &self.spill_records, event);
            if let Some(state) = state {
                self.spilling = state;
                self.spill_timers
                    .owe(spilling::work(&self.spilling), Instant::now());
            }
            for effect in effects {
                match effect {
                    Effect::Record { reserve, record } => self.spill_records.put(reserve, record),
                    Effect::Take {
                        attempt,
                        first,
                        tail,
                        target,
                    } => {
                        drop(settlement.reservation.take());
                        drop(settlement.receipt.take());
                        drop(settlement.refusal.take());
                        drop(settlement.job.take());
                        if let Some((next, next_settlement)) =
                            self.issue_spill_attempt(attempt, first, tail, target)
                        {
                            pending.push_back((next, next_settlement));
                        }
                    }
                    Effect::Finish { attempt } => {
                        if let Some(reserve) = settlement.reserve {
                            if AttemptId(reserve.id) == attempt {
                                if let Some(receipt) = settlement.receipt.take() {
                                    let event = self.finish_spill(attempt, receipt, reserve);
                                    stored |= matches!(
                                        event,
                                        Event::Finished { accepted: true, .. }
                                    );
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
                    Effect::Withdraw => {
                        #[cfg(feature = "bench-window")]
                        self.passage_withdrawn();
                        self.withdraw_spill_wait();
                    }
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
        let after = pause(self.spilling.phase());
        if self.screen.is_some() && after != before {
            self.packer.report_pause(self.sender, after);
        }
        stored
    }

    /// Executes one `Take` decision for the body `target`, whose oldest held
    /// line is `first`. The Reserve carries the feeder's exact
    /// session/generation and the attempt id minted by the machine. A
    /// synchronous result is returned as the next event for the executor's
    /// loop; an issued job or a closed submit completes asynchronously.
    fn issue_spill_attempt(
        &mut self,
        attempt: AttemptId,
        first: LineNo,
        tail: ProtectedTail,
        target: u64,
    ) -> Option<(Event, Settlement)> {
        #[cfg(feature = "bench-window")]
        self.passage_take(target);
        if self.screen.is_none() {
            #[cfg(feature = "bench-window")]
            self.passage_dropped();
            self.window.clear_write_wait();
            self.window.no_job(target);
            return Some((Event::NoJob { attempt }, Settlement::default()));
        }
        let reserve = Reserve {
            session: self.sender.session.0,
            generation: self.sender.generation,
            id: attempt.0,
        };
        let mut estimated = false;
        #[cfg(feature = "bench-window")]
        let took = Instant::now();
        let outcome = {
            let screen = self.screen.as_mut().expect("screen checked above");
            let packer = &*self.packer;
            let sender = self.sender;
            // A request already waiting is asked again where it waits: a new
            // estimate updates it without losing its place, and the budget
            // admits it only for the estimate asked now.
            screen.take_spill_job_for_with(
                reserve,
                target,
                first,
                WINDOW_ROWS,
                tail,
                |estimate| {
                    estimated = true;
                    packer.reserve(sender, Kind::Write, estimate, WaitPriority::Background)
                },
            )
        };
        #[cfg(feature = "bench-window")]
        self.passage_took(took, matches!(outcome, SpillOutcome::Waiting));
        #[cfg(feature = "bench-window")]
        if matches!(outcome, SpillOutcome::NoJob | SpillOutcome::Refused(_)) {
            self.passage_dropped();
        }
        match outcome {
            SpillOutcome::NoJob => {
                self.window.clear_write_wait();
                self.window.no_job(target);
                Some((Event::NoJob { attempt }, Settlement::default()))
            }
            SpillOutcome::Waiting => {
                if estimated {
                    self.window.remember_wait(target, first, tail);
                } else {
                    self.window.clear_write_wait();
                }
                Some((
                    Event::BudgetWaiting { attempt },
                    Settlement::default(),
                ))
            }
            SpillOutcome::Issued { job, token } => {
                self.window.clear_write_wait();
                // A record written goes ahead of the inbox; any other
                // outcome keeps its place there, behind a RoomFreed before it.
                let (written, freed) = (Arc::clone(&self.ahead), self.inbox.clone());
                #[cfg(feature = "bench-window")]
                let mark = self.passage_issued();
                let sent = self.packer.write_spill(
                    job,
                    token,
                    move |result| {
                        #[cfg(feature = "bench-window")]
                        mark();
                        let _ = written.send(Inbound::SpillWritten(result));
                    },
                    move || {
                        let _ = freed.send(Inbound::RoomFreed);
                    },
                );
                if sent {
                    None
                } else {
                    #[cfg(feature = "bench-window")]
                    self.passage_dropped();
                    Some((Event::Closed, Settlement::default()))
                }
            }
            SpillOutcome::Refused(refusal) => {
                self.window.clear_write_wait();
                self.withdraw_spill_wait();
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
        #[cfg(feature = "bench-window")]
        if status == Finished::Accepted {
            self.cycle_written();
        }
        Event::Finished {
            attempt,
            reserve,
            accepted: status == Finished::Accepted,
        }
    }

    /// Translates one worker write result into the domain machine's event
    /// and lets it decide whether to finish, refuse, cancel or continue.
    ///
    /// A record VT accepted lets its job and reservation go: the window
    /// takes its turn now, in this handling, ahead of the output that waits
    /// in the inbox, rather than behind it on a continuation — its body
    /// released and the next write asked for, by what the last facts left to
    /// write where that stands ([`Feeder::write_on`]), or else by facts
    /// gathered anew. That turn is the one a pending continuation would take,
    /// which finds nothing to do then unless this one made progress. A
    /// refusal, a failure, a stale or foreign answer waits for that
    /// continuation as before.
    pub(super) fn spill_written(&mut self, result: SpillWriteResult) -> Flow {
        let mut queue = VecDeque::new();
        self.spill_answered(result, &mut queue);
        self.run_steps(queue)
    }

    /// The same, the steps the window's turn owes left in `queue`.
    pub(super) fn spill_answered(
        &mut self,
        result: SpillWriteResult,
        queue: &mut VecDeque<Step>,
    ) {
        let SpillWriteResult {
            sender,
            job,
            outcome,
            reservation,
        } = result;
        let reserve = job.reserve();
        if sender != self.sender || !self.same_spill_pair(reserve) {
            drop(reservation);
            return;
        }
        #[cfg(feature = "bench-window")]
        let (handled, accepted_before) = (Instant::now(), self.window_written());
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
            },
            SpillWriteOutcome::Panicked => Event::Failed {
                attempt,
                failure: WriteFailure::Stopped(Stop::Failed),
            },
        };
        let stored = self.apply_spill_outcome(event, settlement);
        #[cfg(feature = "bench-window")]
        {
            let accepted = self.window_written() > accepted_before;
            self.passage_answered(handled, accepted);
        }
        let goes_on = stored && !self.closing.load(Ordering::Relaxed);
        if goes_on && self.write_on() {
            return;
        }
        self.window_facts_changed();
        #[cfg(feature = "bench-window")]
        if stored {
            self.gather_for_answer();
        }
        if goes_on {
            self.settle_window(queue);
        }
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

    /// What the quota lacks is counted anew for the write it refused: others
    /// may have freed room since, the word of it still behind in the inbox,
    /// or taken some, which no word tells. History is dropped only for what
    /// it lacks now.
    pub(super) fn spill_quota_now(&mut self) {
        let Phase::Paused {
            stop: Stop::Quota { needed, .. },
            ..
        } = self.spilling.phase()
        else {
            return;
        };
        let missing = self.packer.quota_missing(needed);
        self.spill_event(Event::QuotaNow { missing });
    }

    /// The program's output came: writing paused for long enough is tried
    /// again.
    pub(super) fn spill_output(&mut self) {
        self.spill_resumed(Event::Output);
    }

    /// Feeds `event` to the machine, and has the window policy look again if
    /// it ended a pause; whether it did.
    pub(super) fn spill_resumed(&mut self, event: Event) -> bool {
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

    /// Reports each record a cleanup took out of the history, as
    /// [`Feeder::drain_released`] does, but a copy that has still to read
    /// one is given up instead of keeping its file: what the copies' machine
    /// is to hear of it. Other copies go on.
    pub(super) fn drain_cleared(&mut self) -> Vec<copies::Event> {
        let released = match &mut self.screen {
            Some(screen) => screen.take_released_records(),
            None => return Vec::new(),
        };
        let mut over = Vec::new();
        for reserve in released {
            if !self.same_spill_pair(reserve) {
                continue;
            }
            let given_up = self.give_up_copies_reading(reserve);
            if given_up.is_empty() {
                self.records_gone([reserve]);
            } else {
                self.spill_event(Event::LastFragmentKept { reserve });
                over.extend(given_up);
            }
        }
        over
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
        WriteError::Quota { needed, missing } => WriteFailure::Stopped(Stop::Quota {
            needed: *needed,
            missing: *missing,
        }),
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
        WriteError::FreeSpace
        | WriteError::Refused(Error::Io(_))
        | WriteError::Cleaned(_)
        | WriteError::Leftover { .. } => WriteFailure::Stopped(Stop::Failed),
    }
}
