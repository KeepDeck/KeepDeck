//! The spill-write machine's request for the write budget: the target's,
//! kept in its place while the target stays, whatever its first line or
//! tail. A pause for the quota as it is counted anew. What a confirmed
//! removal ends. And what is tried again of the removals that failed.

use std::ops::Deref;

use keepdeck_fsm::Work;
use keepdeck_vt::LineNo;

use super::*;

/// The machine's state and the records it goes by, kept as the feeder keeps
/// them.
struct Machine {
    state: Spilling,
    records: Records,
}

impl Machine {
    fn new() -> Self {
        Self {
            state: Spilling::new(),
            records: Records::default(),
        }
    }
}

impl Deref for Machine {
    type Target = Spilling;

    fn deref(&self) -> &Spilling {
        &self.state
    }
}

/// What `event` decides of `machine`, which stays as it is.
fn update(machine: &Machine, event: Event) -> Next<Spilling, Effect> {
    super::update(&machine.state, &machine.records, event)
}

/// The protected tail that begins at line `first`.
fn from(first: u64) -> ProtectedTail {
    ProtectedTail::Between {
        first: Some(LineNo(first)),
    }
}

/// A machine whose attempt for `target` by `tail` waits for the budget.
fn waiting(target: u64, tail: ProtectedTail) -> Machine {
    let mut state = Machine::new();
    step(
        &mut state,
        Event::WindowChoice {
            target: Some(target),
            first: LineNo(0),
            tail,
            ready: true,
        },
    );
    let Phase::Active { attempt, .. } = state.phase() else {
        panic!("an active attempt, not {:?}", state.phase());
    };
    step(&mut state, Event::BudgetWaiting { attempt });
    assert_eq!(state.phase(), Phase::WaitingBudget { tail });
    state
}

#[test]
fn the_same_target_by_a_new_first_line_and_tail_is_asked_again_where_it_waits() {
    let mut state = waiting(7, from(300));
    let effects = step(
        &mut state,
        Event::WindowChoice {
            target: Some(7),
            first: LineNo(5),
            tail: from(400),
            ready: true,
        },
    );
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
    step(&mut state, Event::BudgetWaiting { attempt });
    assert_eq!(state.phase(), Phase::WaitingBudget { tail: from(400) });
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

/// `machine` moved on by `event`; the effects it asks for, besides what
/// changes in the records, which comes before all of them.
fn step(machine: &mut Machine, event: Event) -> Vec<Effect> {
    let Next { state, effects } = update(machine, event);
    if let Some(state) = state {
        machine.state = state;
    }
    let mut asked: Vec<Effect> = Vec::new();
    for effect in effects {
        if let Effect::Record { reserve, record } = effect {
            assert_eq!(asked, [], "the records change first");
            machine.records.put(reserve, record);
        } else {
            asked.push(effect);
        }
    }
    asked
}

/// A write begun; its attempt.
fn begun(state: &mut Machine) -> AttemptId {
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
fn stored(state: &mut Machine) -> Reserve {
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
fn stopped(state: &mut Machine, stop: Stop) -> Vec<Effect> {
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
    let mut state = Machine::new();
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
    let mut active = Machine::new();
    begun(&mut active);
    let mut closed = Machine::new();
    stopped(&mut closed, lacks(8));
    step(&mut closed, Event::Closed);
    let others = [
        Stop::NoSpace { missing: Some(8) },
        Stop::NoSpace { missing: None },
        Stop::Refused,
        Stop::Failed,
    ];
    let paused = others.map(|stop| {
        let mut state = Machine::new();
        stopped(&mut state, stop);
        state
    });
    let states = [Machine::new(), waiting(7, from(300)), active, closed];
    for state in states.into_iter().chain(paused) {
        for missing in [0, 3] {
            let event = Event::QuotaNow { missing };
            assert_eq!(update(&state, event), stay(), "{:?}", state.phase());
        }
    }
}

#[test]
fn a_stuck_record_is_tried_once_more_for_room_freed_and_not_for_the_quota_counted_anew() {
    let mut state = Machine::new();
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

/// What the one timer `state` needs, a second long, brings.
fn waited(state: &Spilling) -> Event {
    let owed: Vec<_> = work(state).into_iter().collect();
    let [Work::After(delay, event)] = owed[..] else {
        panic!("one timer, not {owed:?}");
    };
    assert_eq!(delay, Duration::from_secs(1));
    event
}

#[test]
fn a_removal_that_failed_is_tried_once_more_a_second_later_and_then_no_more_by_itself() {
    let mut state = Machine::new();
    let reserve = stored(&mut state);
    let gone = Event::LastFragmentGone { reserve };
    assert_eq!(step(&mut state, gone), [Effect::Remove { reserve }]);
    assert_eq!(work(&state), Owed::nothing(), "nothing failed yet");

    let outcome = RemovalOutcome::Failed;
    let failed = Event::RemovalResult { reserve, outcome };
    assert_eq!(step(&mut state, failed), [], "not tried again at once");
    assert!(state.leaving() && !state.stuck(), "it is waited for still");
    let retry = waited(&state);

    assert_eq!(step(&mut state, retry), [Effect::Remove { reserve }]);
    assert!(state.leaving() && !state.stuck(), "tried once more");
    assert_eq!(work(&state), Owed::nothing(), "the wait is over");
    assert_eq!(update(&state, retry), stay(), "one try for one wait");

    assert_eq!(step(&mut state, failed), []);
    assert!(state.stuck() && !state.leaving(), "nobody waits for it now");
    assert_eq!(work(&state), Owed::nothing(), "no other wait");
    assert_eq!(update(&state, retry), stay());
}

/// A record stored that left the history, its removal asked for; its key.
fn removing(state: &mut Machine) -> Reserve {
    let reserve = stored(state);
    let gone = Event::LastFragmentGone { reserve };
    assert_eq!(step(state, gone), [Effect::Remove { reserve }]);
    reserve
}

/// The remove command for `reserve` came to `outcome`.
fn came(reserve: Reserve, outcome: RemovalOutcome) -> Event {
    Event::RemovalResult { reserve, outcome }
}

/// Nothing told of `reserve` changes `state` or asks for anything: it holds no
/// such record.
fn unheld(state: &Machine, reserve: Reserve) {
    let outcomes = [
        RemovalOutcome::Removed,
        RemovalOutcome::Failed,
        RemovalOutcome::Refused,
    ];
    let told = outcomes.into_iter().flat_map(|outcome| {
        [
            came(reserve, outcome),
            Event::ReadRemoval { reserve, outcome },
        ]
    });
    let left = [
        Event::LastFragmentGone { reserve },
        Event::LastFragmentKept { reserve },
    ];
    for event in told.chain(left) {
        assert_eq!(update(state, event), stay(), "{event:?}");
    }
}

/// The room of a confirmed removal is told once: to the pause it finds, or to
/// the one the write under way would come to. The next failure pauses again,
/// and the same confirmation once more ends nothing, nor does one of a record
/// never held.
#[test]
fn a_confirmed_removal_ends_one_pause_whether_the_write_failed_before_it_or_after() {
    let outcome = RemovalOutcome::Removed;
    for by_read in [false, true] {
        // A read's word has the remove command sent once more.
        let confirmed = |reserve| match by_read {
            false => (came(reserve, outcome), vec![]),
            true => (
                Event::ReadRemoval { reserve, outcome },
                vec![Effect::Remove { reserve }],
            ),
        };
        let mut state = Machine::new();
        let [paused, writing] = [(); 2].map(|()| removing(&mut state));
        let never = Reserve { id: 99, ..paused };

        assert_eq!(stopped(&mut state, Stop::Failed), []);
        unheld(&state, never);
        let (event, asked) = confirmed(paused);
        assert_eq!(step(&mut state, event), asked);
        assert_eq!(state.phase(), Phase::Idle, "by read: {by_read}");
        assert_eq!(stopped(&mut state, Stop::Failed), []);
        unheld(&state, paused);

        let attempt = begun(&mut state);
        let active = state.phase();
        unheld(&state, paused);
        unheld(&state, never);
        let (event, asked) = confirmed(writing);
        assert_eq!(step(&mut state, event), asked);
        assert_eq!(state.phase(), active, "the write goes on");
        assert!(!state.leaving(), "both are off the disk");
        let failure = WriteFailure::Stopped(Stop::Failed);
        let failed = Event::Failed { attempt, failure };
        assert_eq!(step(&mut state, failed), [Effect::Cancel { attempt }]);
        assert_eq!(state.phase(), Phase::Idle, "by read: {by_read}");
        assert_eq!(stopped(&mut state, Stop::Failed), []);
        unheld(&state, writing);
    }
}

/// Closed at once or by the write under way, with room told of while it was.
#[test]
fn a_closed_generation_tries_no_removal_again_and_no_confirmation_revives_it() {
    for by_write in [false, true] {
        let mut state = Machine::new();
        let [failed, out, confirmed] = [(); 3].map(|()| removing(&mut state));
        step(&mut state, came(failed, RemovalOutcome::Failed));
        let retry = waited(&state);
        let attempt = begun(&mut state);
        step(&mut state, came(confirmed, RemovalOutcome::Removed));

        let write_failed = |failure| Event::Failed { attempt, failure };
        let closing = match by_write {
            false => Event::Closed,
            true => write_failed(WriteFailure::Closed),
        };
        step(&mut state, closing);
        assert_eq!(state.phase(), Phase::Closed, "by the write: {by_write}");
        assert_eq!(work(&state), Owed::nothing(), "no wait is left");

        assert_eq!(step(&mut state, came(out, RemovalOutcome::Failed)), []);
        assert!(state.stuck(), "the first failure is the last");
        assert_eq!(work(&state), Owed::nothing(), "nor does one begin");
        for event in [
            retry,
            write_failed(WriteFailure::Stopped(Stop::Failed)),
            Event::RoomFreed,
            Event::Cleaned,
        ] {
            assert_eq!(update(&state, event), stay(), "{event:?}");
        }

        for reserve in [out, failed] {
            let removed = came(reserve, RemovalOutcome::Removed);
            assert_eq!(step(&mut state, removed), []);
            assert_eq!(state.phase(), Phase::Closed);
        }
        assert!(!state.stuck() && !state.leaving(), "both are off the disk");
    }
}

/// A removal that fails while others wait is of the next round, so it waits
/// its full time. A round asks in the order of the keys, whatever the order
/// they failed in, and only for what is not confirmed by then.
#[test]
fn removals_confirmed_in_any_order_leave_the_rest_to_two_rounds() {
    let mut state = Machine::new();
    let records = [(); 5].map(|()| stored(&mut state));
    for at in [3, 0, 4, 1, 2] {
        let reserve = records[at];
        let gone = Event::LastFragmentGone { reserve };
        assert_eq!(step(&mut state, gone), [Effect::Remove { reserve }]);
        assert_eq!(update(&state, gone), stay(), "asked for once");
    }
    let failed = |at: usize| came(records[at], RemovalOutcome::Failed);
    let removed = |at: usize| came(records[at], RemovalOutcome::Removed);
    let remove = |at: usize| Effect::Remove {
        reserve: records[at],
    };

    assert_eq!(step(&mut state, failed(3)), []);
    let first = waited(&state);
    for event in [failed(4), failed(0), removed(1), failed(2)] {
        assert_eq!(step(&mut state, event), []);
        assert_eq!(waited(&state), first, "one wait at a time");
    }

    assert_eq!(step(&mut state, first), [remove(3)]);
    let second = waited(&state);
    assert_eq!(update(&state, first), stay(), "that wait is over");
    for at in [3, 2] {
        assert_eq!(step(&mut state, removed(at)), []);
        assert_eq!(waited(&state), second);
    }

    assert_eq!(step(&mut state, second), [remove(0), remove(4)]);
    assert_eq!(work(&state), Owed::nothing(), "no third round");
    assert_eq!(step(&mut state, failed(4)), []);
    assert!(state.stuck() && state.leaving(), "one stuck, one out");
    assert_eq!(step(&mut state, removed(0)), []);
    assert!(state.stuck() && !state.leaving(), "one stuck");
    assert_eq!(step(&mut state, removed(4)), []);
    assert!(!state.stuck() && !state.leaving(), "all off the disk");
    for reserve in records {
        unheld(&state, reserve);
    }
}

/// By a cleanup, or by a quota that refuses still after another terminal
/// freed room: every record stuck is asked for, in the order of the keys and
/// not of the refusals. One stored, one waiting for its round and one whose
/// removal is out are not.
#[test]
fn all_records_stuck_and_no_others_are_tried_once_more() {
    for by_quota in [false, true] {
        let mut state = Machine::new();
        stored(&mut state);
        let [first, waits, second, _out] = [(); 4].map(|()| removing(&mut state));
        for event in [
            came(second, RemovalOutcome::Refused),
            came(first, RemovalOutcome::Refused),
            came(waits, RemovalOutcome::Failed),
        ] {
            assert_eq!(step(&mut state, event), []);
        }

        let asked = if by_quota {
            assert_eq!(step(&mut state, Event::RoomFreed), []);
            stopped(&mut state, lacks(8))
        } else {
            step(&mut state, Event::Cleaned)
        };
        let removals = [first, second].map(|reserve| Effect::Remove { reserve });
        assert_eq!(asked, removals, "by the quota: {by_quota}");
        assert_eq!(step(&mut state, Event::Cleaned), [], "asked for already");
    }
}
