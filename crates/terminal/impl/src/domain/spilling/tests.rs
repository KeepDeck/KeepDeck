//! The spill-write machine's request for the write budget: the target's,
//! kept in its place while the target stays, whatever its first line or
//! tail. A pause for the quota as it is counted anew. And what is tried again
//! of the removals that failed.

use keepdeck_fsm::Work;
use keepdeck_vt::LineNo;

use super::*;

/// The protected tail that begins at line `first`.
fn from(first: u64) -> ProtectedTail {
    ProtectedTail::Between {
        first: Some(LineNo(first)),
    }
}

/// A machine whose attempt for `target` by `tail` waits for the budget.
fn waiting(target: u64, tail: ProtectedTail) -> Spilling {
    let chosen = update(
        &Spilling::new(),
        Event::WindowChoice {
            target: Some(target),
            first: LineNo(0),
            tail,
            ready: true,
        },
    );
    let state = chosen.state.expect("the choice starts an attempt");
    let Phase::Active { attempt, .. } = state.phase() else {
        panic!("an active attempt, not {:?}", state.phase());
    };
    let waited = update(&state, Event::BudgetWaiting { attempt });
    let state = waited.state.expect("the attempt waits for the budget");
    assert_eq!(state.phase(), Phase::WaitingBudget { tail });
    state
}

#[test]
fn the_same_target_by_a_new_first_line_and_tail_is_asked_again_where_it_waits() {
    let state = waiting(7, from(300));
    let Next { state, effects } = update(
        &state,
        Event::WindowChoice {
            target: Some(7),
            first: LineNo(5),
            tail: from(400),
            ready: true,
        },
    );
    let state = state.expect("a new attempt for the same target");
    let Phase::Active { tail, attempt } = state.phase() else {
        panic!("an active attempt, not {:?}", state.phase());
    };
    assert_eq!(tail, from(400), "the new tail");
    assert_eq!(
        effects,
        [Effect::Take {
            attempt,
            first: LineNo(5),
            tail: from(400),
            target: 7
        }],
        "taken again by its new first line and tail, the request not withdrawn"
    );
    let waited = update(&state, Event::BudgetWaiting { attempt });
    assert_eq!(
        waited.state.expect("it waits again").phase(),
        Phase::WaitingBudget { tail: from(400) }
    );
}

#[test]
fn another_target_withdraws_the_request_before_it_is_taken() {
    let state = waiting(7, from(300));
    let Next { effects, .. } = update(
        &state,
        Event::WindowChoice {
            target: Some(8),
            first: LineNo(256),
            tail: from(300),
            ready: true,
        },
    );
    assert!(
        matches!(effects[..], [Effect::Withdraw, Effect::Take { target: 8, .. }]),
        "the first target's request withdrawn, then the second taken: {effects:?}"
    );
}

/// `state` moved on by `event`; the effects it asks for.
fn step(state: &mut Spilling, event: Event) -> Vec<Effect> {
    let Next {
        state: next,
        effects,
    } = update(state, event);
    if let Some(next) = next {
        *state = next;
    }
    effects
}

/// A write begun; its attempt.
fn begun(state: &mut Spilling) -> AttemptId {
    let choice = Event::WindowChoice {
        target: Some(7),
        first: LineNo(0),
        tail: from(300),
        ready: true,
    };
    step(state, choice);
    let Phase::Active { attempt, .. } = state.phase() else {
        panic!("an active attempt, not {:?}", state.phase());
    };
    attempt
}

/// A record written and stored; its key.
fn stored(state: &mut Spilling) -> Reserve {
    let attempt = begun(state);
    let reserve = Reserve {
        session: 1,
        generation: 0,
        id: attempt.0,
    };
    let accepted = true;
    let finished = Event::Finished {
        attempt,
        reserve,
        accepted,
    };
    assert_eq!(step(state, finished), []);
    reserve
}

/// A write begun and stopped by `stop`; what is asked for besides the
/// attempt's cancelling.
fn stopped(state: &mut Spilling, stop: Stop) -> Vec<Effect> {
    let attempt = begun(state);
    let failure = WriteFailure::Stopped(stop);
    let mut effects = step(state, Event::Failed { attempt, failure });
    assert_eq!(effects.remove(0), Effect::Cancel { attempt });
    assert_eq!(
        state.phase(),
        Phase::Paused {
            stop,
            rested: false
        }
    );
    effects
}

/// The quota lacks `missing` bytes of a record's 10.
fn lacks(missing: u64) -> Stop {
    Stop::Quota {
        needed: 10,
        missing,
    }
}

#[test]
fn a_pause_for_the_quota_goes_by_what_it_lacks_now_and_ends_once_the_record_fits() {
    let mut state = Spilling::new();
    assert_eq!(stopped(&mut state, lacks(8)), []);
    assert_eq!(step(&mut state, Event::QuotaNow { missing: 3 }), []);
    assert_eq!(
        state.phase(),
        Phase::Paused {
            stop: lacks(3),
            rested: false
        }
    );
    assert_eq!(step(&mut state, Event::QuotaNow { missing: 0 }), []);
    assert_eq!(state.phase(), Phase::Idle);
    // Another terminal took the room first: refused once more, by what it
    // lacks then.
    assert_eq!(stopped(&mut state, lacks(5)), []);
}

#[test]
fn the_quota_counted_anew_changes_no_other_pause_or_phase() {
    let mut active = Spilling::new();
    begun(&mut active);
    let mut closed = Spilling::new();
    stopped(&mut closed, lacks(8));
    step(&mut closed, Event::Closed);
    let others = [
        Stop::NoSpace { missing: Some(8) },
        Stop::NoSpace { missing: None },
        Stop::Refused,
        Stop::Failed,
    ];
    let paused = others.map(|stop| {
        let mut state = Spilling::new();
        stopped(&mut state, stop);
        state
    });
    let states = [Spilling::new(), waiting(7, from(300)), active, closed];
    for state in states.into_iter().chain(paused) {
        for missing in [0, 3] {
            let event = Event::QuotaNow { missing };
            assert_eq!(update(&state, event), stay(), "{:?}", state.phase());
        }
    }
}

#[test]
fn a_stuck_record_is_tried_once_more_for_room_freed_and_not_for_the_quota_counted_anew() {
    let mut state = Spilling::new();
    let reserve = stored(&mut state);
    step(&mut state, Event::LastFragmentGone { reserve });
    let outcome = RemovalOutcome::Refused;
    step(&mut state, Event::RemovalResult { reserve, outcome });
    assert!(state.stuck());

    assert_eq!(stopped(&mut state, lacks(8)), []);
    assert_eq!(step(&mut state, Event::QuotaNow { missing: 0 }), []);
    assert_eq!(stopped(&mut state, lacks(8)), [], "no word came");
    assert_eq!(step(&mut state, Event::QuotaNow { missing: 0 }), []);
    assert_eq!(stopped(&mut state, Stop::NoSpace { missing: Some(8) }), []);
    // Another terminal freed room, but not enough of the quota's.
    assert_eq!(step(&mut state, Event::RoomFreed), []);
    assert_eq!(state.phase(), Phase::Idle);
    assert_eq!(stopped(&mut state, lacks(8)), [Effect::Remove { reserve }]);
    step(&mut state, Event::RemovalResult { reserve, outcome });
    assert!(state.stuck(), "and stuck again");
    assert_eq!(step(&mut state, Event::QuotaNow { missing: 0 }), []);
    assert_eq!(stopped(&mut state, lacks(8)), [], "once for that word");
}

#[test]
fn a_removal_that_failed_is_tried_once_more_a_second_later_and_then_no_more_by_itself() {
    let mut state = Spilling::new();
    let reserve = stored(&mut state);
    let gone = Event::LastFragmentGone { reserve };
    assert_eq!(step(&mut state, gone), [Effect::Remove { reserve }]);
    assert_eq!(work(&state), Owed::nothing(), "nothing failed yet");

    let outcome = RemovalOutcome::Failed;
    let failed = Event::RemovalResult { reserve, outcome };
    assert_eq!(step(&mut state, failed), [], "not tried again at once");
    assert!(state.leaving() && !state.stuck(), "it is waited for still");
    let owed: Vec<_> = work(&state).into_iter().collect();
    let [Work::After(delay, retry)] = owed[..] else {
        panic!("one timer, not {owed:?}");
    };
    assert_eq!(delay, Duration::from_secs(1));

    assert_eq!(step(&mut state, retry), [Effect::Remove { reserve }]);
    assert!(state.leaving() && !state.stuck(), "tried once more");
    assert_eq!(work(&state), Owed::nothing(), "the wait is over");
    assert_eq!(update(&state, retry), stay(), "one try for one wait");

    assert_eq!(step(&mut state, failed), []);
    assert!(state.stuck() && !state.leaving(), "nobody waits for it now");
    assert_eq!(work(&state), Owed::nothing(), "no other wait");
    assert_eq!(update(&state, retry), stay());
}
