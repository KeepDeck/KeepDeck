//! The spill-write machine's request for the write budget: the target's,
//! kept in its place while the target stays, whatever its first line or
//! tail.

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
