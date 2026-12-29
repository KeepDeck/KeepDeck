use super::*;
use wire::{GitIndexAction, GitIndexDecision, GitIndexOutcome, GitIndexPlan, GitIndexRequest};

fn selected() -> State {
    let mut state = update(&reading(1), finish(1, 1)).state.unwrap();
    state
        .selected
        .as_mut()
        .unwrap()
        .comparison
        .accept("1", "v", &mut vec![]);
    state
}

fn prepare_event() -> Event {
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
    }
}

fn prepare() -> State {
    update(&selected(), prepare_event()).state.unwrap()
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

fn commit(attempt: u64) -> Event {
    Event::Commit {
        ask: 4,
        key: "1".into(),
        owner: "owner".into(),
        roots: roots(1),
        request: wire::GitLocalCommitRequest {
            id: "c243605d-d325-4f34-955d-a1274cef7348".into(),
            version: "v".into(),
            attempt,
            message: "private draft".into(),
        },
    }
}

#[test]
fn commit_requires_the_live_checkout_and_its_accepted_snapshot() {
    let active = selected();
    let mut folder = active.clone();
    folder.selected.as_mut().unwrap().extent = Some(GitExtent::Folder);
    let mut moved = commit(1);
    if let Event::Commit { roots: sample, .. } = &mut moved {
        *sample = roots(2);
    }
    let unopened = update(&reading(1), finish(1, 1)).state.unwrap();
    for (state, event, error) in [
        (folder, commit(1), GitFailure::NotCheckout),
        (unopened, commit(1), GitFailure::Stale),
        (active, moved, GitFailure::Revoked),
    ] {
        let effects = update(&state, event).effects;
        assert!(effects.contains(&Effect::Answer(4, Err(error))));
        assert!(!effects.iter().any(|e| matches!(e, Effect::Commit { .. })));
    }
}

#[test]
fn commit_excludes_index_writes_and_consumes_even_a_busy_attempt() {
    let applying = update(&ready(), decide(GitIndexDecision::Apply))
        .state
        .unwrap();
    for state in [prepare(), ready(), applying] {
        assert_eq!(
            update(&state, commit(1)).effects,
            [Effect::Answer(4, Err(GitFailure::Busy))]
        );
    }
    let started = update(&selected(), commit(1));
    assert!(matches!(
        started.effects.as_slice(),
        [Effect::Commit { generation: 1, .. }]
    ));
    assert!(!format!("{:?}", started.effects).contains("private draft"));
    let running = started.state.unwrap();
    assert_eq!(
        update(&running, prepare_event()).effects,
        [Effect::Answer(2, Err(GitFailure::Busy))]
    );
    let duplicate = update(&running, commit(2));
    assert_eq!(
        duplicate.effects,
        [Effect::Answer(4, Err(GitFailure::Busy))]
    );
    let completed = Event::Committed {
        ask: 4,
        key: "1".into(),
        result: Ok(wire::GitCommitResult::Unknown),
    };
    let finished = update(&duplicate.state.unwrap(), completed.clone())
        .state
        .unwrap();
    for attempt in [1, 2] {
        assert_eq!(
            update(&finished, commit(attempt)).effects,
            [Effect::Answer(4, Err(GitFailure::Stale))]
        );
    }
    let revoked = update(&running, Event::Revoke(None)).state.unwrap();
    assert_eq!(
        update(&revoked, completed).effects,
        [Effect::Answer(
            4,
            Ok(Observed::CommitResult(wire::GitCommitResult::Unknown))
        )]
    );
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
