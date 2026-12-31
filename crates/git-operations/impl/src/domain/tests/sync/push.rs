use super::*;
use crate::domain::sync::{Branch, Direct, Inspection, Upstream};
use wire::{GitPushHistory, GitPushMode, GitPushPlan};

fn sending(present: bool) -> State {
    let mut state = selected();
    let offers = Arc::make_mut(
        state
            .selected
            .as_mut()
            .unwrap()
            .sync
            .offers
            .as_mut()
            .unwrap(),
    );
    offers.push(
        &preferences(),
        &Branch {
            name: "main".into(),
            head: "a".repeat(40),
            push_remote: None,
            upstream: Some(Upstream {
                remote: "a".into(),
                reference: "refs/heads/main".into(),
                tracking: "refs/remotes/a/main".into(),
                present,
            }),
        },
        GitContact {
            purpose: GitContactPurpose::Check,
            scope: "1".into(),
            version: "v".into(),
            token: "push".into(),
            name: "a".into(),
            direction: GitDirection::Push,
            access: GitAccess::Anonymous,
            address: "https://example.invalid/a".into(),
        },
        true,
    );
    assert!(matches!(step(&mut state,start(2,"push")).as_slice(),
        [Effect::InspectContact{plan, inspection:Inspection::Direct(Direct::Push{publish}), ..}]
        if *publish != present && matches!(&plan.purpose,GitContactPurpose::PublishBranch{force:None,branch,..} if branch=="main")));
    state
}

fn result(mode: GitPushMode, present: bool) -> Event {
    let history = GitPushHistory {
        branch: "main".into(),
        mode,
        outgoing: vec![],
        lost: vec![],
        outgoing_total: 1,
        lost_total: 0,
        destination: "bound".into(),
    };
    let plan = GitPushPlan {
        history: Some(history),
        scope: "1".into(),
        version: "v".into(),
        token: "lease".into(),
        name: "a".into(),
        reference: "refs/heads/main".into(),
        before: present.then(|| "b".repeat(40)),
        after: Some("a".repeat(40)),
        contact: "push".into(),
    };
    Event::ReadFinished {
        ask: 2,
        key: "1".into(),
        roots: roots(1),
        result: Ok(Observed::Approved(Approval::Push(Arc::new(plan)))),
    }
}

#[test]
fn normal_push_never_grants_force_or_recreates_a_disappearing_branch() {
    for mode in [GitPushMode::Diverged, GitPushMode::Force] {
        let mut state = sending(true);
        assert_eq!(
            step(&mut state, result(mode, true)),
            [
                Effect::StopPlan,
                Effect::Answer(2, Err(GitFailure::PushDiverged))
            ]
        );
        assert_eq!(
            step(&mut state, start(3, "push")),
            [Effect::Answer(3, Err(GitFailure::Stale))]
        );
    }
    assert_eq!(
        step(&mut sending(true), result(GitPushMode::Normal, false)),
        [
            Effect::StopPlan,
            Effect::Answer(2, Err(GitFailure::RemoteMissing))
        ]
    );
    assert!(matches!(
        step(&mut sending(false), result(GitPushMode::Normal, false)).as_slice(),
        [Effect::RunOperation { .. }]
    ));
}

#[test]
fn a_revoked_inspection_or_a_racing_peer_cannot_retry_or_force_a_push() {
    let mut state = sending(true);
    step(&mut state, Event::Revoke(None));
    assert!(step(&mut state, result(GitPushMode::Normal, true)).is_empty());

    let mut state = sending(true);
    assert!(matches!(
        step(&mut state, result(GitPushMode::Normal, true)).as_slice(),
        [Effect::RunOperation { .. }]
    ));
    let rejected = Event::OperationApplied {
        ask: 2,
        key: "1".into(),
        result: Err(GitFailure::PushRejected),
    };
    assert_eq!(
        step(&mut state, rejected),
        [Effect::Answer(2, Err(GitFailure::PushRejected))]
    );
    assert_eq!(
        step(&mut state, start(3, "push")),
        [Effect::Answer(3, Err(GitFailure::Stale))]
    );
}

#[test]
fn up_to_date_needs_no_write_and_an_uncertain_dispatch_keeps_its_result_after_revoke() {
    let mut state = sending(true);
    let unchanged = Event::ReadFinished {
        ask: 2,
        key: "1".into(),
        roots: roots(1),
        result: Err(GitFailure::RemoteAlreadyCurrent),
    };
    assert!(
        matches!(step(&mut state,unchanged).as_slice(),[Effect::StopPlan,Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==Outcome::Empty)
    );
    let mut state = sending(true);
    assert!(
        matches!(step(&mut state,result(GitPushMode::Normal,true)).as_slice(),[Effect::RunOperation{request:OperationWrite::Start{plan:Approval::Push(p),..},..}] if p.token=="lease")
    );
    for outcome in [Outcome::Completed, Outcome::Unknown] {
        let mut running = state.clone();
        let revoked = step(&mut running, Event::Revoke(None));
        assert!(!revoked.iter().any(|e| matches!(e, Effect::Answer(2, _))));
        assert!(
            matches!(step(&mut running,applied(outcome)).as_slice(),[Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==outcome && r.fetched.is_empty())
        );
    }
}
