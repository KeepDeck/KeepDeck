//! The spill-write machine's request for the write budget: the target's,
//! kept in its place while the target stays, whatever its keep.

use super::*;

/// A machine whose attempt for `target` at `keep` waits for the budget.
fn waiting(target: u64, keep: usize) -> Spilling {
    let chosen = update(
        &Spilling::new(),
        Event::WindowChoice {
            target: Some(target),
            keep,
            ready: true,
        },
    );
    let state = chosen.state.expect("the choice starts an attempt");
    let Phase::Active { attempt, .. } = state.phase() else {
        panic!("an active attempt, not {:?}", state.phase());
    };
    let waited = update(&state, Event::BudgetWaiting { attempt });
    let state = waited.state.expect("the attempt waits for the budget");
    assert_eq!(state.phase(), Phase::WaitingBudget { keep });
    state
}

#[test]
fn the_same_target_at_a_new_keep_is_asked_again_where_it_waits() {
    let state = waiting(7, 3);
    let Next { state, effects } = update(
        &state,
        Event::WindowChoice {
            target: Some(7),
            keep: 4,
            ready: true,
        },
    );
    let state = state.expect("a new attempt for the same target");
    let Phase::Active { keep, attempt } = state.phase() else {
        panic!("an active attempt, not {:?}", state.phase());
    };
    assert_eq!(keep, 4, "the new keep");
    assert_eq!(
        effects,
        [Effect::Take {
            attempt,
            keep: 4,
            target: 7
        }],
        "taken again at the new keep, the request not withdrawn"
    );
    let waited = update(&state, Event::BudgetWaiting { attempt });
    assert_eq!(
        waited.state.expect("it waits again").phase(),
        Phase::WaitingBudget { keep: 4 }
    );
}

#[test]
fn another_target_withdraws_the_request_before_it_is_taken() {
    let state = waiting(7, 3);
    let Next { effects, .. } = update(
        &state,
        Event::WindowChoice {
            target: Some(8),
            keep: 3,
            ready: true,
        },
    );
    assert!(
        matches!(effects[..], [Effect::Withdraw, Effect::Take { target: 8, .. }]),
        "the first target's request withdrawn, then the second taken: {effects:?}"
    );
}
