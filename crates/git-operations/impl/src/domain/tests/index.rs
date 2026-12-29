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
fn only_the_latest_conflict_can_authorize_a_write_on_the_live_checkout() {
    let read = |ask| Event::Conflict {
        ask,
        owner: "owner".into(),
        key: "1".into(),
        roots: roots(1),
        request: wire::GitConflictRequest {
            version: "v".into(),
            index: 0,
            attempt: ask,
        },
    };
    let done = |ask| Event::ReadFinished {
        ask,
        key: "1".into(),
        roots: roots(1),
        result: Ok(Observed::Conflict {
            file: Box::new(wire::GitConflictFile {
                scope: "1".into(),
                version: "v".into(),
                index: 0,
                token: ask.to_string(),
                working: String::new(),
                blocks: vec![],
            }),
            stamp: "private stamp".into(),
        }),
    };
    let save = |generation| Event::SaveResolution {
        ask: 7,
        owner: "owner".into(),
        key: "1".into(),
        roots: roots(generation),
        request: wire::GitResolutionRequest {
            version: "v".into(),
            index: 0,
            token: "6".into(),
            text: "private draft".into(),
        },
    };
    let first = update(&selected(), read(5)).state.unwrap();
    let next = update(&first, read(6));
    assert!(next.effects.contains(&Effect::StopConflict));
    assert!(next
        .effects
        .contains(&Effect::Answer(5, Err(GitFailure::Stale))));
    let open = update(&next.state.unwrap(), done(6)).state.unwrap();
    let late = update(&open, done(5));
    assert!(late.state.is_none() && late.effects.is_empty());
    assert!(update(&open, save(2))
        .effects
        .contains(&Effect::Answer(7, Err(GitFailure::Revoked))));
    let committing = update(&open, commit(1)).state.unwrap();
    assert_eq!(
        update(&committing, save(1)).effects,
        [Effect::Answer(7, Err(GitFailure::Busy))]
    );
    let writing = update(&open, save(1));
    assert!(
        matches!(writing.effects.as_slice(), [Effect::SaveResolution { request, .. }]
        if request.token == "private stamp")
    );
    assert!(!format!("{:?}", writing.effects).contains("private draft"));
    let running = writing.state.unwrap();
    assert_eq!(
        update(&running, prepare_event()).effects,
        [Effect::Answer(2, Err(GitFailure::Busy))]
    );
    assert_eq!(
        update(&running, commit(1)).effects,
        [Effect::Answer(4, Err(GitFailure::Busy))]
    );
}

#[test]
fn submodule_start_keeps_its_pinned_inputs_until_the_matching_write_finishes() {
    let preview = |attempt| Event::Preview {
        ask: 10 + attempt,
        key: "1".into(),
        owner: "owner".into(),
        roots: roots(1),
        request: Preview::Submodule(wire::GitSubmoduleRequest {
            version: "v".into(),
            path: "lib".into(),
            index: "a".repeat(40),
            current: Some("b".repeat(40)),
            access: None,
            attempt,
        }),
    };
    let pending = update(&selected(), preview(1)).state.unwrap();
    let ready = update(
        &pending,
        Event::ReadFinished {
            ask: 11,
            key: "1".into(),
            roots: roots(1),
            result: Ok(Observed::Approved(Approval::Submodule(Arc::new(
                wire::GitSubmodulePlan {
                    scope: "1".into(),
                    version: "v".into(),
                    token: "local".into(),
                    path: "lib".into(),
                    index: "a".repeat(40),
                    current: Some("b".repeat(40)),
                    address: None,
                    contact: None,
                },
            )))),
        },
    ).state.unwrap();
    let running = update(
        &ready,
        Event::StartPlan {
            ask: 20,
            key: "1".into(),
            owner: "owner".into(),
            roots: roots(1),
            request: wire::GitStartRequest { id: "write".into(), token: "local".into() },
        },
    );
    assert!(matches!(running.effects.as_slice(), [Effect::RunOperation { ask: 20, .. }]));
    let running = running.state.unwrap();
    // Nothing has run the write effect yet. A ReadPlan here would clear
    // the held input before Ready::take can claim it in the worker.
    assert_eq!(
        update(&running, preview(2)).effects,
        [Effect::Answer(12, Err(GitFailure::Busy))]
    );
    let finished = update(
        &running,
        Event::OperationApplied {
            ask: 20,
            key: "1".into(),
            result: Ok(wire::GitConflictOutcome::Completed),
        },
    ).state.unwrap();
    assert!(matches!(update(&finished, preview(3)).effects.as_slice(), [Effect::ReadPlan { .. }]));
}

#[test]
fn cancellation_before_publication_retires_only_the_matching_commit_grant() {
    let pending = update(
        &selected(),
        Event::Preview {
            ask: 2,
            owner: "owner".into(),
            key: "1".into(),
            roots: roots(1),
            request: Preview::Commit(wire::GitCommitPlanRequest {
                version: "v".into(),
                message: "subject".into(),
                amend: false,
                public_key: Some("key".into()),
                attempt: 1,
            }),
        },
    )
    .state
    .unwrap();
    let approved = update(
        &pending,
        Event::ReadFinished {
            ask: 2,
            key: "1".into(),
            roots: roots(1),
            result: Ok(Observed::CommitApproved(Arc::new(wire::GitCommitPlan {
                scope: "1".into(),
                version: "v".into(),
                token: "approved".into(),
                tree: "a".repeat(40),
                amend: None,
                fingerprint: Some("key".into()),
            }))),
        },
    )
    .state
    .unwrap();
    let publish = || Event::PublishCommit {
        ask: 3,
        owner: "owner".into(),
        key: "1".into(),
        roots: roots(1),
        request: wire::GitStartRequest {
            id: "request".into(),
            token: "approved".into(),
        },
    };
    for (owner, key, token) in [
        ("other", "1", "approved"),
        ("owner", "2", "approved"),
        ("owner", "1", "other"),
        ("owner", "1", "approved"),
    ] {
        let cancelled = update(
            &approved,
            Event::CancelCommit {
                owner: owner.into(),
                key: key.into(),
                token: token.into(),
            },
        );
        let result = update(cancelled.state.as_ref().unwrap_or(&approved), publish());
        if (owner, key, token) == ("owner", "1", "approved") {
            assert_eq!(cancelled.effects, [Effect::CancelCommit("approved".into())]);
            assert_eq!(result.effects, [Effect::Answer(3, Err(GitFailure::Stale))]);
        } else {
            assert!(matches!(result.effects.as_slice(), [Effect::Commit { .. }]));
        }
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
