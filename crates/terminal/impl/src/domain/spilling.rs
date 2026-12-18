//! The decision state of writing history records to the spill store for one
//! terminal generation.
//!
//! The machine owns only the phase and the next attempt identity: it takes
//! facts as events and returns effects for the feeder to execute. A write
//! attempt is active until its I/O outcome arrives. A disk error or worker
//! panic cancels the attempt's VT cell, preserving the source, and pauses
//! the phase; a new readiness fact, confirmed space release, depth change or
//! cleanup may start at most one new attempt per event. A repeated failure
//! pauses again without another attempt. Output and timers are not events of
//! this machine and never resume a pause. A closed generation is absorbing.
//! A permanent preparation refusal is executed through `Refuse` and the
//! machine continues with the next candidate. File accounting and removal
//! transitions are separate from this state.

use keepdeck_fsm::{stay, to, Next};

/// One spill-write attempt minted by this machine. The feeder forms the VT
/// [`Reserve`](keepdeck_vt::Reserve) with this attempt's numeric id.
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
    /// Any other disk or write failure.
    Disk,
    /// The worker panicked while preparing or writing.
    Panicked,
}

/// Facts that can change the spill-write phase or report one attempt.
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
    /// it with the receipt, then the next candidate may be taken.
    Written { attempt: AttemptId },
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
    /// The generation or its worker stopped accepting work.
    Closed,
    /// A removal was confirmed to have released stored space.
    SpaceReleased,
    /// A history cleanup/clear fact occurred.
    Cleaned,
}

/// What the feeder executes after a phase decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Take one candidate for this attempt id and keep depth, then report
    /// its admission outcome back as `NoJob`, `BudgetWaiting`, or leave the
    /// phase active once the worker accepts it.
    Take { attempt: AttemptId, keep: usize },
    /// Apply the receipt of the active successful write to VT.
    Finish { attempt: AttemptId },
    /// Apply the permanent refusal of the active write to VT.
    Refuse { attempt: AttemptId },
    /// Cancel the active VT spill job, preserving its source.
    Cancel { attempt: AttemptId },
    /// Remove any waiting write-budget request.
    Withdraw,
}

/// One terminal generation's pure spill-write phase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spilling {
    next_id: Option<u64>,
    phase: Phase,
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
        }
    }

    /// The current phase, for observation by the owner and tests.
    pub fn phase(&self) -> Phase {
        self.phase
    }

    fn take_id(&mut self) -> Option<AttemptId> {
        let id = self.next_id?;
        self.next_id = id.checked_add(1);
        Some(AttemptId(id))
    }
}

/// Applies one fact to the spill-write phase and returns the effects the
/// feeder must execute in order.
pub fn update(state: &Spilling, event: Event) -> Next<Spilling, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    match event {
        Event::DepthChanged { keep, ready } => depth(&mut next, keep, ready, &mut effects),
        Event::Ready => {
            if let Phase::WaitingReady { keep } | Phase::Paused { keep } = next.phase {
                begin(&mut next, keep, true, &mut effects);
            }
        }
        Event::BudgetWake => {
            if let Phase::WaitingBudget { keep } = next.phase {
                begin(&mut next, keep, true, &mut effects);
            }
        }
        Event::NoJob { attempt } => {
            if let Phase::Active {
                attempt: active, ..
            } = next.phase
            {
                if active == attempt {
                    next.phase = Phase::Idle;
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
                }
            }
        }
        Event::Written { attempt } => {
            if let Phase::Active {
                keep,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    effects.push(Effect::Finish { attempt });
                    begin(&mut next, keep, true, &mut effects);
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
                    effects.push(Effect::Refuse { attempt });
                    begin(&mut next, keep, true, &mut effects);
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
                    next.phase = failed_phase(keep, failure, ready);
                    effects.push(Effect::Cancel { attempt });
                }
            }
        }
        Event::Closed => {
            if matches!(next.phase, Phase::WaitingBudget { .. }) {
                effects.push(Effect::Withdraw);
            }
            next.phase = Phase::Closed;
        }
        Event::SpaceReleased | Event::Cleaned => {
            if let Phase::Paused { keep } = next.phase {
                begin(&mut next, keep, true, &mut effects);
            }
        }
    }
    let mut done = if next == *state { stay() } else { to(next) };
    for effect in effects {
        done = done.run(effect);
    }
    done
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

fn failed_phase(keep: usize, failure: WriteFailure, ready: bool) -> Phase {
    match failure {
        WriteFailure::Closed => Phase::Closed,
        WriteFailure::NotOpen if !ready => Phase::WaitingReady { keep },
        WriteFailure::NotOpen | WriteFailure::Disk | WriteFailure::Panicked => {
            Phase::Paused { keep }
        }
    }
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
