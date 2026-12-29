use super::*;
use wire::{GitIndexAction, GitIndexDecision, GitIndexOutcome, GitIndexPlan, GitIndexRequest};

fn prepare() -> State {
    let mut state = update(&reading(1), finish(1, 1)).state.unwrap();
    state
        .selected
        .as_mut()
        .unwrap()
        .comparison
        .accept("1", "v", &mut vec![]);
    update(
        &state,
        Event::PrepareIndex {
            ask: 2,
            key: "1".into(),
            owner: "owner".into(),
            roots: roots(1),
            request: GitIndexRequest {
                version: "v".into(),
                action: GitIndexAction::Stage,
                selection: wire::GitIndexSelection::Files { indices: vec![0] },
                attempt: 1,
            },
        },
    )
    .state
    .unwrap()
}

fn ready() -> State {
    update(
        &prepare(),
        Event::Prepared {
            ask: 2,
            key: "1".into(),
            roots: roots(1),
            result: Ok(GitIndexPlan {
                id: "plan".into(),
                action: GitIndexAction::Stage,
                changes: vec![],
            }),
        },
    )
    .state
    .unwrap()
}

fn decide(decision: GitIndexDecision) -> Event {
    Event::DecideIndex {
        ask: 3,
        key: "1".into(),
        owner: "owner".into(),
        roots: roots(1),
        id: "plan".into(),
        decision,
    }
}

#[test]
fn confirmation_cannot_outlive_a_plan_or_its_directory() {
    let state = ready();
    for event in [
        Event::ExpireIndex("plan".into()),
        Event::Roots(roots(2)),
        Event::Revoke(None),
    ] {
        let abandoned = update(&state, event);
        assert!(abandoned.effects.contains(&Effect::DropIndex));
        let next = update(&abandoned.state.unwrap(), decide(GitIndexDecision::Apply));
        assert!(matches!(
            next.effects.as_slice(),
            [Effect::Answer(
                3,
                Err(GitFailure::Revoked | GitFailure::Stale)
            )]
        ));
    }
    let cancelled = update(&state, decide(GitIndexDecision::Cancel))
        .state
        .unwrap();
    assert_eq!(
        update(&cancelled, decide(GitIndexDecision::Apply)).effects,
        [Effect::Answer(
            3,
            Ok(Observed::Outcome(GitIndexOutcome::Cancelled))
        )]
    );
}

#[test]
fn a_double_click_cannot_publish_twice_and_departure_does_not_cancel_publication() {
    let first = update(&ready(), decide(GitIndexDecision::Apply));
    assert!(matches!(
        first.effects.as_slice(),
        [Effect::ApplyIndex { generation: 1, .. }]
    ));
    let running = first.state.unwrap();
    for decision in [
        GitIndexDecision::Cancel,
        GitIndexDecision::Apply,
        GitIndexDecision::Status,
    ] {
        assert_eq!(
            update(&running, decide(decision)).effects,
            [Effect::Answer(
                3,
                Ok(Observed::Outcome(GitIndexOutcome::Applying))
            )]
        );
    }
    let gone = update(&running, Event::Revoke(None)).state.unwrap();
    let result = update(
        &gone,
        Event::Applied {
            ask: 3,
            key: "1".into(),
            result: Ok(GitIndexOutcome::Applied),
        },
    );
    assert_eq!(
        result.effects,
        [Effect::Answer(
            3,
            Ok(Observed::Outcome(GitIndexOutcome::Applied))
        )]
    );
}
