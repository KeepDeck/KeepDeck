//! The decision state of writing history records to the spill store and
//! accounting for their removal, for one terminal generation.
//!
//! The machine owns the write phase, the next attempt identity, the counts of
//! the records out of the history, and the one coalesced space-release fact
//! deferred during an active write. The records themselves ([`Records`]),
//! keyed by their full VT [`Reserve`], are kept beside it: a decision reads
//! them and tells what changes there. It takes facts as events and returns
//! effects for the feeder to execute. What is written, and when, the window
//! policy chooses ([`Event::WindowChoice`]): the machine starts no attempt of
//! its own. A write attempt is active until its I/O outcome arrives. A lack of
//! room, a disk error or a worker panic cancels the attempt's VT cell,
//! preserving the source, and pauses the phase, which keeps the reason
//! ([`Stop`]) until it goes on; a new readiness fact, confirmed space release
//! or cleanup ends the pause, and the policy may choose again. A repeated
//! failure pauses again, for its own reason. A pause for a full disk or a
//! passing failure is also ended by the program's output, once [`WRITE_RETRY`]
//! is over: with none coming nothing piles up, so nothing is tried. No timer
//! resumes a pause by itself. A closed generation is absorbing. A permanent
//! preparation refusal is executed through `Refuse`.
//!
//! Removal is part of this machine, but its file commands remain feeder
//! effects. The last held fragment leaving or VT rejecting a successful write
//! starts exactly one removal; a record a copy has still to read is kept until
//! then. A record out of the history counts as leaving until its removal is
//! settled, so no more is dropped for room meanwhile. A confirmed removal
//! releases the record entry instead of keeping completed records. One that
//! failed is tried once more, after [`REMOVAL_RETRY`]; when that fails too, or
//! trying again is no use, the record is stuck: its file still takes its
//! space, nobody waits for it, and only a confirmation, however late, ends
//! that; it is asked for again only as another terminal frees room, or as
//! the person asks it ([`Event::Cleaned`]). A closed generation tries nothing again: its directory's closing
//! removes what is left.
//!
//! A read result's independent removal outcome is accounted once before any
//! frame decision; its confirmation is the same confirmation path as a remove
//! command result, and a confirmed read sends the one repeat command that
//! consumes the worker's confirmation marker. With the current single worker,
//! a remove command cannot run while a read hold exists, so `Deferred` cannot
//! be reached through that worker; the record state therefore has no separate
//! Deferred state. A Deferred outcome is neither a confirmation nor a failure:
//! the record stays removing until the read tells how its removal went.
//!
//! Space is reported released only by a confirmed removal, once per tracked
//! record, and coalesced into one deferred signal while a write is active. A
//! retryable failure consumes that signal once; success or closing clears it.
//!
//! The quota and the disk are shared, so another terminal's confirmed removal
//! may end a pause for want of room here too ([`Event::RoomFreed`]), and only
//! such a pause: the write is tried again first, for what it lacks now. It
//! says nothing of this terminal's own files. But if the quota still refuses,
//! those stuck are tried once more, once for that signal however many came
//! meanwhile: whatever kept them may have passed as well.
//!
//! That word may come behind the decision to drop history for the quota, so
//! what the quota lacks is counted anew right before it
//! ([`Event::QuotaNow`]): a pause it no longer asks for ends, any other goes
//! by the count of now. It says nothing of the records stuck, which wait for
//! the word itself.
//!
//! History dropped for room on the disk ([`Event::MadeRoom`]) may give it
//! none: others may take it, or keep it for themselves. A later refusal that
//! lacks no less tells so, and dropping more is futile until a record is
//! written. The quota counts what is freed itself.

use std::collections::BTreeMap;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_vt::{LineNo, ProtectedTail, Reserve};

/// How long after removals failed they are tried again.
pub const REMOVAL_RETRY: Duration = Duration::from_secs(1);

/// How long after a failed write output does not have it tried again.
pub const WRITE_RETRY: Duration = Duration::from_secs(10);

/// One spill-write attempt minted by this machine. The feeder forms the VT
/// [`Reserve`] with this attempt's numeric id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttemptId(pub u64);

/// What the terminal's spill-write phase is waiting on now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No body is chosen.
    Idle,
    /// The body chosen waits for the run path's readiness fact.
    WaitingReady,
    /// The body chosen by the protected tail `tail` waits for admission by
    /// the shared write budget.
    WaitingBudget { tail: ProtectedTail },
    /// One spill job is out for this attempt, its body chosen by `tail`.
    Active {
        tail: ProtectedTail,
        attempt: AttemptId,
    },
    /// Writing is paused, for the reason `stop` names; the source is
    /// preserved in VT and a new resume fact may try again: output too once
    /// it has `rested`.
    Paused { stop: Stop, rested: bool },
    /// The generation is closed and no fact revives it.
    Closed,
}

/// Why writing is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The quota shared by every terminal lacked `missing` bytes to fit a
    /// record that takes `needed`.
    Quota { needed: u64, missing: u64 },
    /// The disk had no room for a record: it lacked `missing` bytes of what
    /// the record takes with what is kept free, or, with none named, filled up
    /// as it was written.
    NoSpace { missing: Option<u64> },
    /// The record itself was refused: another try would do no better.
    Refused,
    /// Anything else: a disk error, free space that could not be read, or a
    /// worker panic. It may pass.
    Failed,
}

impl Stop {
    /// Whether output has the write tried again. Room under the quota is told
    /// of when it comes.
    fn retried(self) -> bool {
        match self {
            Stop::NoSpace { .. } | Stop::Failed => true,
            Stop::Quota { .. } | Stop::Refused => false,
        }
    }
}

/// The I/O failure facts a worker reports before the phase decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteFailure {
    /// The session generation's directory is closed.
    Closed,
    /// The record was not written, for this reason.
    Stopped(Stop),
}

/// The removal result delivered by the worker for one full Reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalOutcome {
    /// The record's file and space are confirmed removed.
    Removed,
    /// A read still held the file; removal waits for that read's confirmation.
    Deferred,
    /// Nobody had asked for the removal: what most reads tell.
    NotRequested,
    /// The file could not be removed; another try may do it.
    Failed,
    /// Nothing was removed, and another try would do no better.
    Refused,
}

/// Facts that can change the spill-write phase, record accounting or space
/// release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A new readiness fact arrived for the run path.
    Ready,
    /// Taking the body found no job for this active attempt.
    NoJob { attempt: AttemptId },
    /// Taking the body received a waiting budget decision for this
    /// active attempt.
    BudgetWaiting { attempt: AttemptId },
    /// The worker wrote the record for this active attempt; VT must finish
    /// it with the receipt before the record is decided.
    Written { attempt: AttemptId },
    /// VT finished the written record for this active attempt.
    Finished {
        attempt: AttemptId,
        reserve: Reserve,
        accepted: bool,
    },
    /// The worker permanently refused preparation for this active attempt;
    /// VT must refuse its block.
    Refused { attempt: AttemptId },
    /// The worker failed or panicked for this active attempt.
    Failed {
        attempt: AttemptId,
        failure: WriteFailure,
    },
    /// The window policy selected (`Some`) or cleared (`None`) the exact
    /// body it wants written, with its oldest held line `first`, where VT
    /// finds it by number, the protected tail it chose by, the body to lie
    /// wholly before its first line, and current run-path readiness; a
    /// clear's `first` and `tail` are read by nothing. The policy decides
    /// anew on later facts; the machine never chooses another target or
    /// boundary itself.
    WindowChoice {
        target: Option<u64>,
        first: LineNo,
        tail: ProtectedTail,
        ready: bool,
    },
    /// The generation or its worker stopped accepting work.
    Closed,
    /// Another terminal's files were confirmed off the disk.
    RoomFreed,
    /// The quota, counted anew, lacks `missing` bytes to fit the record the
    /// pause names, 0 when it fits.
    QuotaNow { missing: u64 },
    /// History was dropped for the room the pause names.
    MadeRoom,
    /// The person asked for a cleanup of the history: a pause ends, and the
    /// records stuck are tried once more.
    Cleaned,
    /// The last held fragment carrying this record left the history, and
    /// nothing else needs its file, or does any more.
    LastFragmentGone { reserve: Reserve },
    /// It left the history, but a copy has still to read the record: its
    /// file goes once [`LastFragmentGone`](Self::LastFragmentGone) is told.
    LastFragmentKept { reserve: Reserve },
    /// One remove command finished with this outcome for the full Reserve.
    RemovalResult {
        reserve: Reserve,
        outcome: RemovalOutcome,
    },
    /// One read result carried its independent removal outcome for the full
    /// Reserve; it is accounted once regardless of the read frame's fate.
    ReadRemoval {
        reserve: Reserve,
        outcome: RemovalOutcome,
    },
    /// The wait of this round of failed removals is over.
    RemovalRetry { round: u64 },
    /// The program's output came.
    Output,
    /// The pause lasted [`WRITE_RETRY`].
    Rested,
}

/// What the feeder executes after a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Hold `record` at `reserve` in the [`Records`]; none takes it away. Told
    /// before any other effect, so the records agree with the state by the
    /// time anything is done.
    Record {
        reserve: Reserve,
        record: Option<Record>,
    },
    /// Take exactly the body identity chosen by the window policy for this
    /// attempt id, found by its oldest held line `first`, and the protected
    /// tail it was chosen by, then report its admission
    /// outcome back as `NoJob`, `BudgetWaiting`, or leave the phase active
    /// once the worker accepts it.
    Take {
        attempt: AttemptId,
        first: LineNo,
        tail: ProtectedTail,
        target: u64,
    },
    /// Apply the receipt of the active successful write to VT.
    Finish { attempt: AttemptId },
    /// Apply the permanent refusal of the active write to VT.
    Refuse { attempt: AttemptId },
    /// Cancel the active VT spill job, preserving its source.
    Cancel { attempt: AttemptId },
    /// Remove any waiting write-budget request.
    Withdraw,
    /// Send one remove command for this tracked record: its removal, the one
    /// more try after it failed or after another terminal freed room, or the
    /// protocol repeat after a read confirmation.
    Remove { reserve: Reserve },
}

/// How a written record stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Record {
    /// VT holds the accepted record and its file exists.
    Stored,
    /// Out of the history, its file kept for a copy to read.
    Kept,
    /// One removal has been initiated and not yet confirmed.
    Removing,
    /// It failed, and is tried once more when the wait of `round` is over.
    Failed { round: u64 },
    /// Tried once more, not yet confirmed.
    Retrying,
    /// Not removed, and not tried again but after [`Event::RoomFreed`]: its
    /// file still takes its space.
    Stuck,
}

/// The records stored or removing, keyed by their full Reserve. There may be
/// many, so they are no part of the state, which every decision copies: the
/// feeder keeps them, and changes them only as [`Effect::Record`] tells.
#[derive(Debug, Default)]
pub struct Records(BTreeMap<Reserve, Record>);

impl Records {
    /// Holds `record` at `reserve`; none takes it away.
    pub fn put(&mut self, reserve: Reserve, record: Option<Record>) {
        match record {
            Some(record) => self.0.insert(reserve, record),
            None => self.0.remove(&reserve),
        };
    }
}

/// The records as one event finds them, and their changes it decides: one at
/// most for each record, so what is read here is never behind.
struct Held<'a> {
    records: &'a Records,
    changes: Vec<Effect>,
}

impl Held<'_> {
    fn get(&self, reserve: &Reserve) -> Option<Record> {
        self.records.0.get(reserve).copied()
    }
}

/// One terminal generation's pure spill-write state and the counts of its
/// [`Records`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spilling {
    next_id: Option<u64>,
    phase: Phase,
    /// How many records are out of the history, their removal not settled.
    leaving: usize,
    /// How many of them are out of the history, kept for a copy.
    kept: usize,
    /// How many of them are stuck.
    stuck: usize,
    /// The round of failed removals that waits, or waited last. One that
    /// fails while a round waits is of the next, so each waits its full time.
    round: u64,
    /// Whether that round still waits.
    retry_due: bool,
    /// At least one confirmed removal released space while a write attempt
    /// was active; coalesced until that attempt ends.
    space_released: bool,
    /// Another terminal freed room while records here were stuck: they are
    /// tried once more if the quota refuses the next write.
    unstick: bool,
    /// What the disk lacked when history was last dropped for room on it,
    /// until a record is written.
    made_room: Option<u64>,
    /// The exact body identity selected by the window policy for the
    /// current waiting or active attempt.
    target: Option<u64>,
}

impl Default for Spilling {
    fn default() -> Self {
        Self::new()
    }
}

impl Spilling {
    pub fn new() -> Self {
        Self {
            next_id: Some(0),
            phase: Phase::Idle,
            leaving: 0,
            kept: 0,
            stuck: 0,
            round: 0,
            retry_due: false,
            space_released: false,
            unstick: false,
            made_room: None,
            target: None,
        }
    }

    /// The current phase, for observation by the owner and tests.
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Whether a record that left the history is still to free its space on
    /// the disk: its removal is not settled, or waits for a copy.
    pub fn leaving(&self) -> bool {
        self.leaving > 0 || self.kept > 0
    }

    /// Whether all such records wait for a copy: none frees its space before
    /// the copy is over with it.
    pub fn kept(&self) -> bool {
        self.leaving == 0 && self.kept > 0
    }

    /// Whether dropping more history may free nothing: a record dropped
    /// before could not be removed, or the disk lacks no less than it did
    /// when history was last dropped for it.
    pub fn futile(&self) -> bool {
        let no_less = match (self.phase, self.made_room) {
            (
                Phase::Paused {
                    stop: Stop::NoSpace { missing: Some(now) },
                    ..
                },
                Some(before),
            ) => now >= before,
            _ => false,
        };
        self.stuck() || no_less
    }

    /// Whether a record that left the history keeps its space on the disk: it
    /// could not be removed, and is not tried again by itself.
    pub fn stuck(&self) -> bool {
        self.stuck > 0
    }

    /// The body identity chosen by the window policy for the current
    /// waiting or active attempt.
    pub fn target(&self) -> Option<u64> {
        self.target
    }

    /// `record` to be `held` at `reserve` in place of what is there — none
    /// takes it away — and counted.
    fn put(&mut self, held: &mut Held<'_>, reserve: Reserve, record: Option<Record>) {
        let old = held.get(&reserve);
        held.changes.push(Effect::Record { reserve, record });
        if let Some(count) = old.and_then(|old| self.count(old)) {
            *count -= 1;
        }
        if let Some(count) = record.and_then(|record| self.count(record)) {
            *count += 1;
        }
    }

    /// The count `record` is in, if any.
    fn count(&mut self, record: Record) -> Option<&mut usize> {
        match record {
            Record::Stored => None,
            Record::Kept => Some(&mut self.kept),
            Record::Removing | Record::Failed { .. } | Record::Retrying => {
                Some(&mut self.leaving)
            }
            Record::Stuck => Some(&mut self.stuck),
        }
    }

    /// The next round of failed removals begins to wait.
    fn begin_round(&mut self) {
        self.round += 1;
        self.retry_due = true;
    }

    fn take_id(&mut self) -> Option<AttemptId> {
        let id = self.next_id?;
        self.next_id = id.checked_add(1);
        Some(AttemptId(id))
    }
}

/// The timers the state needs: the wait of the round of failed removals, and
/// a pause's before output may end it. Two pauses have a write between them,
/// so each has its own wait. A closed generation needs none.
pub fn work(state: &Spilling) -> Owed<Effect, Event> {
    let mut owed = Owed::nothing();
    if state.phase == Phase::Closed {
        return owed;
    }
    if state.retry_due {
        owed = owed.after(REMOVAL_RETRY, Event::RemovalRetry { round: state.round });
    }
    if let Phase::Paused {
        stop,
        rested: false,
        ..
    } = state.phase
    {
        if stop.retried() {
            owed = owed.after(WRITE_RETRY, Event::Rested);
        }
    }
    owed
}

/// Applies one fact to the spill state, by the `records` held now, and returns
/// the effects the feeder must execute in order: what changes in the records
/// first.
pub fn update(state: &Spilling, records: &Records, event: Event) -> Next<Spilling, Effect> {
    let mut next = state.clone();
    let mut held = Held {
        records,
        changes: Vec::new(),
    };
    let mut effects = Vec::new();
    match event {
        Event::Ready => {
            if matches!(next.phase, Phase::WaitingReady | Phase::Paused { .. }) {
                next.phase = Phase::Idle;
                next.target = None;
            }
        }
        Event::WindowChoice {
            target,
            first,
            tail,
            ready,
        } => window_choice(&mut next, target, first, tail, ready, &mut effects),
        Event::NoJob { attempt } => {
            if let Phase::Active {
                attempt: active, ..
            } = next.phase
            {
                if active == attempt {
                    next.phase = Phase::Idle;
                    next.space_released = false;
                    next.target = None;
                    effects.push(Effect::Withdraw);
                }
            }
        }
        Event::BudgetWaiting { attempt } => {
            if let Phase::Active {
                tail,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    next.phase = Phase::WaitingBudget { tail };
                    next.space_released = false;
                }
            }
        }
        Event::Written { attempt } => {
            if let Phase::Active {
                attempt: active, ..
            } = next.phase
            {
                if active == attempt {
                    effects.push(Effect::Finish { attempt });
                }
            }
        }
        Event::Finished {
            attempt,
            reserve,
            accepted,
        } => {
            if let Phase::Active {
                attempt: active, ..
            } = next.phase
            {
                if active == attempt {
                    next.space_released = false;
                    next.unstick = false;
                    next.made_room = None;
                    if accepted {
                        next.put(&mut held, reserve, Some(Record::Stored));
                    } else {
                        if held.get(&reserve).is_none() {
                            effects.push(Effect::Remove { reserve });
                        }
                        next.put(&mut held, reserve, Some(Record::Removing));
                    }
                    next.phase = Phase::Idle;
                    next.target = None;
                }
            }
        }
        Event::Refused { attempt } => {
            if let Phase::Active {
                attempt: active, ..
            } = next.phase
            {
                if active == attempt {
                    next.space_released = false;
                    effects.push(Effect::Refuse { attempt });
                    next.phase = Phase::Idle;
                    next.target = None;
                }
            }
        }
        Event::Failed { attempt, failure } => {
            if let Phase::Active {
                attempt: active, ..
            } = next.phase
            {
                if active == attempt {
                    effects.push(Effect::Cancel { attempt });
                    let released = std::mem::take(&mut next.space_released);
                    next.target = None;
                    match failure {
                        WriteFailure::Closed => next.phase = Phase::Closed,
                        WriteFailure::Stopped(_) if released => next.phase = Phase::Idle,
                        WriteFailure::Stopped(stop) => {
                            pause(&mut next, &mut held, stop, &mut effects);
                        }
                    }
                }
            }
        }
        Event::Closed => {
            if matches!(next.phase, Phase::WaitingBudget { .. }) {
                effects.push(Effect::Withdraw);
            }
            next.space_released = false;
            next.phase = Phase::Closed;
            next.target = None;
        }
        Event::RoomFreed => room_freed(&mut next),
        Event::QuotaNow { missing: now } => {
            if let Phase::Paused {
                stop: Stop::Quota { missing, .. },
                ..
            } = &mut next.phase
            {
                *missing = now;
                if now == 0 {
                    resume(&mut next);
                }
            }
        }
        Event::MadeRoom => {
            if let Phase::Paused {
                stop: Stop::NoSpace { missing },
                ..
            } = next.phase
            {
                next.made_room = missing;
            }
        }
        Event::Cleaned => {
            resume(&mut next);
            retry_stuck(&mut next, &mut held, &mut effects);
        }
        Event::Output => {
            if matches!(next.phase, Phase::Paused { rested: true, .. }) {
                resume(&mut next);
            }
        }
        Event::Rested => {
            if let Phase::Paused { rested, .. } = &mut next.phase {
                *rested = true;
            }
        }
        Event::LastFragmentGone { reserve } => {
            if let Some(Record::Stored | Record::Kept) = held.get(&reserve) {
                next.put(&mut held, reserve, Some(Record::Removing));
                effects.push(Effect::Remove { reserve });
            }
        }
        Event::LastFragmentKept { reserve } => {
            if held.get(&reserve) == Some(Record::Stored) {
                next.put(&mut held, reserve, Some(Record::Kept));
            }
        }
        Event::RemovalResult { reserve, outcome } => match outcome {
            RemovalOutcome::Removed => {
                confirm_removed(&mut next, &mut held, reserve, false, &mut effects);
            }
            // With one serial worker no read hold overlaps a remove command,
            // so Deferred is not reachable here; if it is supplied anyway the
            // record simply stays as it is until that read's outcome arrives.
            RemovalOutcome::Deferred => {}
            RemovalOutcome::Failed => not_removed(&mut next, &mut held, reserve, true),
            RemovalOutcome::NotRequested | RemovalOutcome::Refused => {
                not_removed(&mut next, &mut held, reserve, false);
            }
        },
        Event::ReadRemoval { reserve, outcome } => match outcome {
            RemovalOutcome::Removed => {
                confirm_removed(&mut next, &mut held, reserve, true, &mut effects);
            }
            // Another read holds the file, or the remove command is still to
            // come and tells how it went itself.
            RemovalOutcome::Deferred | RemovalOutcome::NotRequested => {}
            RemovalOutcome::Failed => not_removed(&mut next, &mut held, reserve, true),
            RemovalOutcome::Refused => not_removed(&mut next, &mut held, reserve, false),
        },
        Event::RemovalRetry { round } => {
            if next.retry_due && round == next.round && next.phase != Phase::Closed {
                retry_removals(&mut next, &mut held, &mut effects);
            }
        }
    }
    let mut done = if next != *state { to(next) } else { stay() };
    for effect in held.changes.into_iter().chain(effects) {
        done = done.run(effect);
    }
    done
}

/// The one confirmation path for a remove-command result and a read result.
/// A duplicate or unknown Reserve has no tracked record and does nothing.
/// A read confirmation of a record asked to go sends the one protocol repeat;
/// both paths then report the released space once.
fn confirm_removed(
    next: &mut Spilling,
    held: &mut Held<'_>,
    reserve: Reserve,
    from_read: bool,
    effects: &mut Vec<Effect>,
) {
    let Some(record) = held.get(&reserve) else {
        return;
    };
    next.put(held, reserve, None);
    if from_read && !matches!(record, Record::Stored | Record::Kept) {
        effects.push(Effect::Remove { reserve });
    }
    emit_space_released(next);
}

/// The one path of a removal that did nothing: tried once more when `again`
/// may help and this was the first try, and stuck otherwise. No space is
/// released. A record with no try out is left as it is.
fn not_removed(next: &mut Spilling, held: &mut Held<'_>, reserve: Reserve, again: bool) {
    let first = match held.get(&reserve) {
        Some(Record::Removing) => true,
        Some(Record::Retrying) => false,
        _ => return,
    };
    if !(first && again) || next.phase == Phase::Closed {
        next.put(held, reserve, Some(Record::Stuck));
        return;
    }
    let round = if next.retry_due {
        next.round + 1
    } else {
        next.begin_round();
        next.round
    };
    next.put(held, reserve, Some(Record::Failed { round }));
}

/// The wait of the current round is over: its records are tried once more,
/// and the next round waits if any failed meanwhile.
fn retry_removals(next: &mut Spilling, held: &mut Held<'_>, effects: &mut Vec<Effect>) {
    next.retry_due = false;
    let mut later = false;
    let records = held.records;
    for (&reserve, &record) in &records.0 {
        let Record::Failed { round } = record else {
            continue;
        };
        if round > next.round {
            later = true;
            continue;
        }
        next.put(held, reserve, Some(Record::Retrying));
        effects.push(Effect::Remove { reserve });
    }
    if later {
        next.begin_round();
    }
}

/// Writing pauses for `stop`. If that is the quota, and another terminal freed
/// room since records here got stuck, each of them is tried once more.
fn pause(next: &mut Spilling, held: &mut Held<'_>, stop: Stop, effects: &mut Vec<Effect>) {
    next.phase = Phase::Paused {
        stop,
        rested: false,
    };
    if !matches!(stop, Stop::Quota { .. }) || !std::mem::take(&mut next.unstick) {
        return;
    }
    retry_stuck(next, held, effects);
}

/// A cleanup the person asked for: each record stuck is tried once more,
/// whatever the pause, as whatever kept it may have passed. Nothing of the
/// history goes for it. A closed generation tries nothing again.
fn retry_stuck(next: &mut Spilling, held: &mut Held<'_>, effects: &mut Vec<Effect>) {
    if next.phase == Phase::Closed {
        return;
    }
    let records = held.records;
    for (&reserve, &record) in &records.0 {
        if record == Record::Stuck {
            next.put(held, reserve, Some(Record::Retrying));
            effects.push(Effect::Remove { reserve });
        }
    }
}

/// Another terminal freed room: a pause for want of it ends, as a release of
/// this terminal's own would end it, and the stuck records may be tried again
/// if that is not enough. A pause for any other reason stays.
fn room_freed(next: &mut Spilling) {
    if next.phase == Phase::Closed {
        return;
    }
    next.unstick = next.stuck();
    if let Phase::Paused {
        stop: Stop::Refused | Stop::Failed,
        ..
    } = next.phase
    {
        return;
    }
    emit_space_released(next);
}

/// The only place a confirmed release reaches the write phase: it ends a pause
/// at once, an active write defers one coalesced signal until that attempt's
/// outcome, and other phases ignore it.
fn emit_space_released(next: &mut Spilling) {
    match next.phase {
        Phase::Paused { .. } => resume(next),
        Phase::Active { .. } => next.space_released = true,
        _ => {}
    }
}

/// A pause ended: the window policy chooses what is tried next. Any other
/// phase stays.
fn resume(next: &mut Spilling) {
    if !matches!(next.phase, Phase::Paused { .. }) {
        return;
    }
    next.space_released = false;
    next.phase = Phase::Idle;
    next.target = None;
}

/// Applies one owner window-policy choice. A selected target starts one
/// attempt for that exact identity, its oldest held line and the protected
/// tail it was chosen by; clearing it withdraws any waiting request without
/// disturbing an accepted write. The request waiting for the budget is the
/// target's: the same target keeps its place in the queue whatever its first
/// line or tail — the new attempt's take asks again with them and its
/// estimate, which updates the request where it waits — and only another
/// target, or a run path not ready, withdraws it.
fn window_choice(
    next: &mut Spilling,
    target: Option<u64>,
    first: LineNo,
    tail: ProtectedTail,
    ready: bool,
    effects: &mut Vec<Effect>,
) {
    match target {
        Some(target) => {
            if matches!(next.phase, Phase::Closed | Phase::Active { .. }) {
                return;
            }
            if let Phase::WaitingBudget { .. } = next.phase {
                if next.target != Some(target) || !ready {
                    effects.push(Effect::Withdraw);
                }
            }
            next.target = Some(target);
            if ready {
                begin(next, first, tail, target, effects);
            } else {
                next.phase = Phase::WaitingReady;
            }
        }
        None => match next.phase {
            Phase::WaitingBudget { .. } => {
                effects.push(Effect::Withdraw);
                next.phase = Phase::Idle;
                next.space_released = false;
                next.target = None;
            }
            Phase::WaitingReady | Phase::Idle => {
                next.phase = Phase::Idle;
                next.target = None;
            }
            Phase::Paused { .. } => next.target = None,
            Phase::Active { .. } | Phase::Closed => {}
        },
    }
}

/// Begins one attempt for `target`; an exhausted attempt id closes the
/// generation.
fn begin(
    next: &mut Spilling,
    first: LineNo,
    tail: ProtectedTail,
    target: u64,
    effects: &mut Vec<Effect>,
) {
    let Some(attempt) = next.take_id() else {
        next.phase = Phase::Closed;
        next.target = None;
        return;
    };
    next.phase = Phase::Active { tail, attempt };
    next.target = Some(target);
    effects.push(Effect::Take {
        attempt,
        first,
        tail,
        target,
    });
}

#[cfg(test)]
mod tests;
