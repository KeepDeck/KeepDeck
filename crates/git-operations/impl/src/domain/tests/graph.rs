use super::*;
use keepdeck_fsm::Work;
use std::time::Duration;

fn step(state: &mut State, event: Event) -> Vec<Effect> {
    let next = update(state, event);
    if let Some(new) = next.state {
        *state = new;
    }
    next.effects
}

fn opened() -> State {
    let mut state = update(&reading(1), finish(1, 1)).state.unwrap();
    state
        .selected
        .as_mut()
        .unwrap()
        .graph
        .accept("1", "v", &mut vec![]);
    state
}

fn read(ask: u64, attempt: u64, next: Option<&str>) -> Event {
    Event::Graph {
        ask,
        key: "1".into(),
        owner: "owner".into(),
        roots: roots(1),
        request: GitGraphRequest {
            version: "v".into(),
            attempt,
            next: next.map(str::to_owned),
        },
    }
}

fn page(ask: u64, attempt: u64, token: &str) -> Event {
    Event::Page {
        ask,
        key: "1".into(),
        attempt,
        roots: roots(1),
        result: Ok(GitGraphPage {
            scope: "1".into(),
            version: "v".into(),
            rows: vec![],
            next: Some(token.into()),
        }),
    }
}

fn stale(ask: u64) -> Effect {
    Effect::Answer(ask, Err(GitFailure::Stale))
}

#[test]
fn reordered_starts_late_results_and_old_timers_cannot_replace_the_live_walk() {
    let mut state = opened();
    step(&mut state, read(2, 1, None));
    step(&mut state, page(2, 1, "first"));
    let timer = work(&state).into_iter().next().unwrap();
    let Work::After(delay, expired) = timer else {
        panic!()
    };
    assert_eq!(delay, Duration::from_secs(60));

    step(&mut state, read(3, 1, Some("first")));
    assert_eq!(step(&mut state, read(4, 1, Some("first"))), [stale(4)]);
    assert!(work(&state).into_iter().next().is_none());
    let moved = step(&mut state, read(5, 3, None));
    assert!(matches!(
        moved.as_slice(),
        [
            Effect::StopGraph,
            Effect::Answer(3, Err(GitFailure::Stale)),
            Effect::ReadPage {
                ask: 5,
                open: true,
                ..
            }
        ]
    ));
    assert_eq!(step(&mut state, read(6, 2, None)), [stale(6)]);
    let mut late = page(3, 1, "lost");
    assert!(step(&mut state, late.clone()).is_empty());
    if let Event::Page { result, .. } = &mut late {
        *result = Err(GitFailure::Changed);
    }
    assert!(step(&mut state, late).is_empty());
    step(&mut state, page(5, 3, "second"));
    assert!(step(&mut state, expired).is_empty());
    assert_eq!(step(&mut state, read(7, 3, Some("first"))), [stale(7)]);
    assert_eq!(step(&mut state, read(8, 1, Some("second"))), [stale(8)]);
    let dirty = Event::Invalidate {
        key: "1".into(),
        lost: false,
    };
    step(&mut state, dirty);
    let timers: Vec<_> = work(&state).into_iter().collect();
    assert_eq!(timers.len(), 2);
    let expiry = Event::Expire {
        key: "1".into(),
        attempt: 3,
        next: "second".into(),
    };
    assert!(timers.contains(&Work::After(Duration::from_secs(60), expiry.clone())));
    assert!(timers.contains(&Work::After(
        Duration::from_millis(100),
        Event::Flush("1".into())
    )));
    assert_eq!(step(&mut state, expiry), [Effect::StopGraph]);
    assert_eq!(step(&mut state, read(9, 3, Some("second"))), [stale(9)]);
}

#[test]
fn log_failure_leaves_snapshot_and_wait_pending_but_loss_of_access_revokes_all_three() {
    let mut state = opened();
    step(&mut state, wait(2));
    step(
        &mut state,
        Event::Snapshot {
            ask: 3,
            owner: "owner".into(),
            key: "1".into(),
            roots: roots(1),
        },
    );
    step(&mut state, read(4, 1, None));
    let mut failed = page(4, 1, "lost");
    if let Event::Page { result, .. } = &mut failed {
        *result = Err(GitFailure::Unavailable);
    }
    assert_eq!(
        step(&mut state, failed),
        [
            Effect::StopGraph,
            Effect::Answer(4, Err(GitFailure::Unavailable))
        ]
    );
    step(&mut state, read(5, 2, None));
    let mut late = page(5, 2, "late");
    if let Event::Page { roots: sample, .. } = &mut late {
        *sample = roots(2);
    }
    for event in [
        late,
        Event::Revoke(None),
        discover(6),
        Event::Bound("new".into()),
    ] {
        let effects = step(&mut state.clone(), event);
        assert!(effects.contains(&Effect::StopGraph));
        for ask in [2, 3, 5] {
            assert!(effects.contains(&Effect::Answer(ask, Err(GitFailure::Revoked))));
        }
    }
    let failed = step(
        &mut state.clone(),
        Event::Observed {
            ask: 3,
            key: "1".into(),
            roots: roots(1),
            result: Err(GitFailure::Unavailable),
        },
    );
    for ask in [2, 3] {
        assert!(failed.contains(&Effect::Answer(ask, Err(GitFailure::Unavailable))));
    }
    assert!(failed.contains(&Effect::Answer(5, Err(GitFailure::Revoked))));
    for event in [
        Event::Page {
            ask: 5,
            attempt: 2,
            key: "1".into(),
            roots: roots(1),
            result: Err(GitFailure::Changed),
        },
        Event::Observed {
            ask: 3,
            key: "1".into(),
            roots: roots(1),
            result: Err(GitFailure::Changed),
        },
    ] {
        let effects = step(&mut state.clone(), event);
        assert!(effects.contains(&Effect::StopGraph));
        for ask in [2, 3, 5] {
            assert!(
                effects.contains(&Effect::Answer(ask, Err(GitFailure::Changed))),
                "{effects:?}"
            );
        }
    }
}

#[test]
fn version_round_trip_does_not_resurrect_a_retired_attempt() {
    let mut state = opened();
    step(&mut state, read(2, 5, None));
    let mut effects = vec![];
    let graph = &mut state.selected.as_mut().unwrap().graph;
    graph.accept("1", "w", &mut effects);
    assert!(effects.contains(&stale(2)) && effects.contains(&Effect::StopGraph));
    graph.accept("1", "v", &mut effects);
    assert_eq!(step(&mut state, read(3, 5, None)), [stale(3)]);
    assert!(step(&mut state, page(2, 5, "old")).is_empty());
}
