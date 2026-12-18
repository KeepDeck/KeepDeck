//! The decision state of writing history records to the spill store and
//! accounting for their removal, for one terminal generation.
//!
//! The machine owns the write phase, the next attempt identity, the actual
//! records keyed by their full VT [`Reserve`], and the one coalesced
//! space-release fact deferred during an active write. It takes facts as
//! events and returns effects for the feeder to execute. A write attempt is
//! active until its I/O outcome arrives. A disk error or worker panic cancels
//! the attempt's VT cell, preserving the source, and pauses the phase; a new
//! readiness fact, confirmed space release, depth change or cleanup may start
//! at most one new attempt per event. A repeated failure pauses again without
//! another attempt. Output and timers are not events of this machine and
//! never resume a pause. A closed generation is absorbing. A permanent
//! preparation refusal is executed through `Refuse` and the machine continues
//! with the next candidate.
//!
//! Removal is part of this machine, but its file commands remain feeder
//! effects. The last held fragment leaving or VT rejecting a successful write
//! starts exactly one removal. A confirmed removal releases the record entry
//! instead of keeping completed records. A read result's independent removal
//! outcome is accounted once before any frame decision; its confirmation is
//! the same confirmation path as a remove command result, and a confirmed
//! read sends the one repeat command that consumes the worker's confirmation
//! marker. With the current single worker, a remove command cannot run while
//! a read hold exists, so `Deferred` cannot be reached through that worker;
//! the record state therefore has no separate Deferred/Repeating states, and
//! a Deferred outcome simply leaves the record removing until a later
//! confirmation. Space is reported released only by a confirmed removal, once
//! per tracked record, and coalesced into one deferred signal while a write is
//! active. A retryable failure consumes that signal once; success or closing
//! clears it.

use std::collections::BTreeMap;

use keepdeck_fsm::{stay, to, Next};
use keepdeck_vt::Reserve;

/// One spill-write attempt minted by this machine. The feeder forms the VT
/// [`Reserve`] with this attempt's numeric id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttemptId(pub u64);

/// What the terminal's spill-write phase is waiting on now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No keep boundary is requested.
    Idle,
    /// A requested boundary waits for the run path's readiness fact.
    WaitingReady { keep: usize },
    /// A candidate waits for admission by the shared write budget.
    WaitingBudget { keep: usize },
    /// One spill job is out for this attempt.
    Active { keep: usize, attempt: AttemptId },
    /// Writing is paused after a disk error or worker panic; the source is
    /// preserved in VT and a new resume fact may try again.
    Paused { keep: usize },
    /// The generation is closed and no fact revives it.
    Closed,
}

/// The I/O failure facts a worker reports before the phase decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteFailure {
    /// The session generation's directory is closed.
    Closed,
    /// The directory was not open when the write was attempted.
    NotOpen,
    /// The instance quota or the free-space floor could not fit the record.
    NoSpace,
    /// Reading the filesystem's available space failed.
    FreeSpace,
    /// Any other disk or write failure.
    Disk,
    /// The worker panicked while preparing or writing.
    Panicked,
}

/// The removal result delivered by the worker for one full Reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalOutcome {
    /// The record's file and space are confirmed removed.
    Removed,
    /// A read still held the file; removal waits for that read's confirmation.
    Deferred,
    /// No removal was performed or it failed; the record remains tracked.
    Unconfirmed,
}

/// Facts that can change the spill-write phase, record accounting or space
/// release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A window policy asks for this keep depth, or changes it, with the
    /// current readiness fact. A changed depth also resumes a pause; the
    /// same depth never does.
    DepthChanged { keep: usize, ready: bool },
    /// A new readiness fact arrived for the run path.
    Ready,
    /// The write-budget wake for a waiting candidate arrived.
    BudgetWake,
    /// Taking a candidate found no job for this active attempt.
    NoJob { attempt: AttemptId },
    /// Taking a candidate received a waiting budget decision for this
    /// active attempt.
    BudgetWaiting { attempt: AttemptId },
    /// The worker wrote the record for this active attempt; VT must finish
    /// it with the receipt before the record and next attempt are decided.
    Written { attempt: AttemptId },
    /// VT finished the written record for this active attempt.
    Finished {
        attempt: AttemptId,
        reserve: Reserve,
        accepted: bool,
    },
    /// The worker permanently refused preparation for this active attempt;
    /// VT must refuse its block and the next candidate may be taken.
    Refused { attempt: AttemptId },
    /// The worker failed or panicked for this active attempt. `ready` is the
    /// readiness fact at the failure.
    Failed {
        attempt: AttemptId,
        failure: WriteFailure,
        ready: bool,
    },
    /// The window policy selected (`Some`) or cleared (`None`) the exact
    /// body it wants written, with the derived `keep` boundary and current
    /// run-path readiness. In this mode the owner re-decides on later facts;
    /// the machine never chooses another target or depth itself.
    WindowChoice {
        target: Option<u64>,
        keep: usize,
        ready: bool,
    },
    /// The generation or its worker stopped accepting work.
    Closed,
    /// A confirmed removal released stored space.
    SpaceReleased,
    /// A history cleanup/clear fact occurred.
    Cleaned,
    /// The last held fragment carrying this record left the history.
    LastFragmentGone { reserve: Reserve },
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
}

/// What the feeder executes after a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Take one candidate for this attempt id and keep depth, then report
    /// its admission outcome back as `NoJob`, `BudgetWaiting`, or leave the
    /// phase active once the worker accepts it.
    Take { attempt: AttemptId, keep: usize },
    /// Take exactly the body identity chosen by the window policy for this
    /// attempt id and derived keep depth.
    TakeTarget {
        attempt: AttemptId,
        keep: usize,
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
    /// Send one remove command for this tracked record. A second effect for
    /// the same record is the protocol repeat after a read confirmation.
    Remove { reserve: Reserve },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Record {
    /// VT holds the accepted record and its file exists.
    Stored,
    /// One removal has been initiated and not yet confirmed.
    Removing,
}

/// One terminal generation's pure spill-write and record state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spilling {
    next_id: Option<u64>,
    phase: Phase,
    /// The actual stored or removing records, keyed by their full Reserve.
    records: BTreeMap<Reserve, Record>,
    /// At least one confirmed removal released space while a write attempt
    /// was active; coalesced until that attempt ends.
    space_released: bool,
    /// Whether window policy scheduling owns attempts instead of the
    /// legacy external keep-depth trigger.
    window: bool,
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
            records: BTreeMap::new(),
            space_released: false,
            window: false,
            target: None,
        }
    }

    /// The current phase, for observation by the owner and tests.
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Whether the owner's window policy drives this write path.
    pub fn is_window(&self) -> bool {
        self.window
    }

    /// The body identity chosen by the window policy for the current
    /// waiting or active attempt.
    pub fn target(&self) -> Option<u64> {
        self.target
    }

    fn take_id(&mut self) -> Option<AttemptId> {
        let id = self.next_id?;
        self.next_id = id.checked_add(1);
        Some(AttemptId(id))
    }
}

/// Applies one fact to the spill state and returns the effects the feeder
/// must execute in order.
pub fn update(state: &Spilling, event: Event) -> Next<Spilling, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    match event {
        Event::DepthChanged { keep, ready } => {
            if !next.window {
                depth(&mut next, keep, ready, &mut effects);
            }
        }
        Event::Ready => {
            if next.window {
                if matches!(next.phase, Phase::WaitingReady { .. } | Phase::Paused { .. }) {
                    next.phase = Phase::Idle;
                    next.target = None;
                }
            } else if let Phase::WaitingReady { keep } | Phase::Paused { keep } = next.phase {
                begin(&mut next, keep, true, &mut effects);
            }
        }
        Event::BudgetWake => {
            if !next.window {
                if let Phase::WaitingBudget { keep } = next.phase {
                    begin(&mut next, keep, true, &mut effects);
                }
            }
        }
        Event::WindowChoice {
            target,
            keep,
            ready,
        } => window_choice(&mut next, target, keep, ready, &mut effects),
        Event::NoJob { attempt } => {
            if let Phase::Active {
                attempt: active, ..
            } = next.phase
            {
                if active == attempt {
                    next.phase = Phase::Idle;
                    next.space_released = false;
                    if next.window {
                        next.target = None;
                    }
                    effects.push(Effect::Withdraw);
                }
            }
        }
        Event::BudgetWaiting { attempt } => {
            if let Phase::Active {
                keep,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    next.phase = Phase::WaitingBudget { keep };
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
                keep,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    next.space_released = false;
                    if accepted {
                        next.records.insert(reserve, Record::Stored);
                    } else if next
                        .records
                        .insert(reserve, Record::Removing)
                        .is_none()
                    {
                        effects.push(Effect::Remove { reserve });
                    }
                    if next.window {
                        next.phase = Phase::Idle;
                        next.target = None;
                    } else {
                        begin(&mut next, keep, true, &mut effects);
                    }
                }
            }
        }
        Event::Refused { attempt } => {
            if let Phase::Active {
                keep,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    next.space_released = false;
                    effects.push(Effect::Refuse { attempt });
                    if next.window {
                        next.phase = Phase::Idle;
                        next.target = None;
                    } else {
                        begin(&mut next, keep, true, &mut effects);
                    }
                }
            }
        }
        Event::Failed {
            attempt,
            failure,
            ready,
        } => {
            if let Phase::Active {
                keep,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    effects.push(Effect::Cancel { attempt });
                    if next.window {
                        let released = std::mem::take(&mut next.space_released);
                        next.target = None;
                        match failure {
                            WriteFailure::Closed => {
                                next.space_released = false;
                                next.phase = Phase::Closed;
                            }
                            _ if released => {
                                next.phase = Phase::Idle;
                            }
                            _ => {
                                next.space_released = false;
                                next.phase = Phase::Paused { keep };
                            }
                        }
                    } else {
                        match failure {
                            WriteFailure::Closed => {
                                next.space_released = false;
                                next.phase = Phase::Closed;
                            }
                            WriteFailure::NotOpen if !ready => {
                                next.space_released = false;
                                next.phase = Phase::WaitingReady { keep };
                            }
                            _ => {
                                if next.space_released {
                                    next.space_released = false;
                                    begin(&mut next, keep, true, &mut effects);
                                } else {
                                    next.phase = Phase::Paused { keep };
                                }
                            }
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
        Event::SpaceReleased => emit_space_released(&mut next, &mut effects),
        Event::Cleaned => {
            if next.window {
                if matches!(next.phase, Phase::Paused { .. }) {
                    next.space_released = false;
                    next.phase = Phase::Idle;
                    next.target = None;
                }
            } else if let Phase::Paused { keep } = next.phase {
                next.space_released = false;
                begin(&mut next, keep, true, &mut effects);
            }
        }
        Event::LastFragmentGone { reserve } => {
            let stored = matches!(next.records.get(&reserve), Some(Record::Stored));
            if stored {
                next.records.insert(reserve, Record::Removing);
                effects.push(Effect::Remove { reserve });
            }
        }
        Event::RemovalResult { reserve, outcome } => match outcome {
            RemovalOutcome::Removed => {
                confirm_removed(&mut next, reserve, false, &mut effects);
            }
            // With one serial worker no read hold overlaps a remove command,
            // so Deferred is not reachable here; if it is supplied anyway the
            // record simply stays Removing until a confirmation arrives.
            RemovalOutcome::Deferred | RemovalOutcome::Unconfirmed => {}
        },
        Event::ReadRemoval { reserve, outcome } => {
            if outcome == RemovalOutcome::Removed {
                confirm_removed(&mut next, reserve, true, &mut effects);
            }
        }
    }
    let mut done = if next == *state { stay() } else { to(next) };
    for effect in effects {
        done = done.run(effect);
    }
    done
}

/// The one confirmation path for a remove-command result and a read result.
/// A duplicate or unknown Reserve has no tracked record and does nothing.
/// A read confirmation of a still-removing record sends the one protocol
/// repeat; both paths then report the released space once.
fn confirm_removed(
    next: &mut Spilling,
    reserve: Reserve,
    from_read: bool,
    effects: &mut Vec<Effect>,
) {
    let Some(record) = next.records.remove(&reserve) else {
        return;
    };
    if from_read && record == Record::Removing {
        effects.push(Effect::Remove { reserve });
    }
    emit_space_released(next, effects);
}

/// The only place a confirmed release reaches the write phase: a pause
/// consumes it immediately for one attempt, an active write defers one
/// coalesced signal until that attempt's outcome, and other phases ignore it.
fn emit_space_released(next: &mut Spilling, effects: &mut Vec<Effect>) {
    if next.window {
        match next.phase {
            Phase::Paused { .. } => {
                next.space_released = false;
                next.phase = Phase::Idle;
                next.target = None;
            }
            Phase::Active { .. } => next.space_released = true,
            _ => {}
        }
        return;
    }
    match next.phase {
        Phase::Paused { keep } => {
            next.space_released = false;
            begin(next, keep, true, effects);
        }
        Phase::Active { .. } => next.space_released = true,
        _ => {}
    }
}

/// A depth request or change. The same depth never resumes a pause: only a
/// changed boundary or the other explicit resume facts do.
fn depth(next: &mut Spilling, keep: usize, ready: bool, effects: &mut Vec<Effect>) {
    match next.phase {
        Phase::Closed => {}
        Phase::Idle => begin(next, keep, ready, effects),
        Phase::WaitingReady { keep: old } => {
            if keep != old {
                next.phase = Phase::WaitingReady { keep };
            }
            if ready {
                begin(next, keep, true, effects);
            }
        }
        Phase::WaitingBudget { keep: old } => {
            if keep != old {
                if ready {
                    begin(next, keep, true, effects);
                } else {
                    next.phase = Phase::WaitingReady { keep };
                    effects.push(Effect::Withdraw);
                }
            }
        }
        Phase::Active {
            keep: old,
            attempt,
        } => {
            if keep != old {
                next.phase = Phase::Active { keep, attempt };
            }
        }
        Phase::Paused { keep: old } => {
            if keep != old {
                begin(next, keep, ready, effects);
            }
        }
    }
}

/// Applies one owner window-policy choice. A selected target starts one
/// attempt for that exact identity and derived keep boundary; clearing it
/// withdraws any waiting request without disturbing an accepted write.
fn window_choice(
    next: &mut Spilling,
    target: Option<u64>,
    keep: usize,
    ready: bool,
    effects: &mut Vec<Effect>,
) {
    next.window = true;
    match target {
        Some(target) => {
            if matches!(next.phase, Phase::Closed | Phase::Active { .. }) {
                return;
            }
            if let Phase::WaitingBudget { keep: old } = next.phase {
                if old != keep || next.target != Some(target) {
                    effects.push(Effect::Withdraw);
                }
            }
            next.target = Some(target);
            if ready {
                begin_window(next, keep, target, effects);
            } else {
                next.phase = Phase::WaitingReady { keep };
            }
        }
        None => match next.phase {
            Phase::WaitingBudget { .. } => {
                effects.push(Effect::Withdraw);
                next.phase = Phase::Idle;
                next.space_released = false;
                next.target = None;
            }
            Phase::WaitingReady { .. } | Phase::Idle => {
                next.phase = Phase::Idle;
                next.target = None;
            }
            Phase::Paused { .. } => next.target = None,
            Phase::Active { .. } | Phase::Closed => {}
        },
    }
}

fn begin_window(
    next: &mut Spilling,
    keep: usize,
    target: u64,
    effects: &mut Vec<Effect>,
) {
    let Some(attempt) = next.take_id() else {
        next.phase = Phase::Closed;
        next.target = None;
        return;
    };
    next.phase = Phase::Active { keep, attempt };
    next.target = Some(target);
    effects.push(Effect::TakeTarget {
        attempt,
        keep,
        target,
    });
}

/// Begins one attempt when ready; a missing readiness fact waits, and an
/// exhausted attempt id closes the generation rather than looping.
fn begin(next: &mut Spilling, keep: usize, ready: bool, effects: &mut Vec<Effect>) {
    if !ready {
        next.phase = Phase::WaitingReady { keep };
        return;
    }
    let Some(attempt) = next.take_id() else {
        next.phase = Phase::Closed;
        return;
    };
    next.phase = Phase::Active { keep, attempt };
    effects.push(Effect::Take { attempt, keep });
}
