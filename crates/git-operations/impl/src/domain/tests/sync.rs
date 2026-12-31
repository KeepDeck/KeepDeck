use super::*;
mod pull;
mod push;
use crate::domain::sync::Offers;
use wire::{
    GitAccess, GitConflictOutcome as Outcome, GitContact, GitContactPurpose, GitContactRequest,
    GitDirection, GitFetchPlan, GitSyncPreferences, GitSyncReceipt, GitSyncStrategy,
    GitTrackingChange,
};

fn preferences() -> GitSyncPreferences {
    GitSyncPreferences {
        remote: None,
        access: vec![],
        pull: GitSyncStrategy::FfOnly,
    }
}

fn selected() -> State {
    let mut state = update(&reading(1), finish(1, 1)).state.unwrap();
    let selected = state.selected.as_mut().unwrap();
    selected.comparison.accept("1", "v", &mut vec![]);
    let contacts = ["a", "b"].into_iter().map(|name| {
        (
            GitContact {
                purpose: GitContactPurpose::Fetch,
                name: name.into(),
                scope: "1".into(),
                version: "v".into(),
                token: name.into(),
                direction: GitDirection::Fetch,
                access: GitAccess::Anonymous,
                address: format!("https://example.invalid/{name}"),
            },
            format!("write-{name}"),
        )
    });
    selected.sync.offers = Some(Arc::new(Offers::fetch(
        "1".into(),
        "v".into(),
        &preferences(),
        None,
        2,
        contacts,
        "all".into(),
    )));
    state
}

fn step(state: &mut State, event: Event) -> Vec<Effect> {
    let next = update(state, event);
    if let Some(new) = next.state {
        *state = new;
    }
    next.effects
}

fn start(ask: u64, id: &str) -> Event {
    Event::StartSync {
        ask,
        key: "1".into(),
        owner: "owner".into(),
        version: "v".into(),
        intent_id: id.into(),
        receipt_id: "receipt".into(),
        roots: roots(1),
    }
}

fn cancel(id: &str) -> Event {
    Event::CancelSync {
        owner: "owner".into(),
        key: "1".into(),
        intent_id: id.into(),
    }
}

fn inspected(name: &str, changed: bool) -> Event {
    let changes = if changed {
        vec![GitTrackingChange {
            reference: format!("refs/remotes/{name}/main"),
            old: None,
            new: Some("a".repeat(40)),
        }]
    } else {
        vec![]
    };
    Event::ReadFinished {
        ask: 2,
        key: "1".into(),
        roots: roots(1),
        result: Ok(Observed::Approved(Approval::Fetch(Arc::new(
            GitFetchPlan {
                scope: "1".into(),
                version: "v".into(),
                name: name.into(),
                token: "write".into(),
                contact: name.into(),
                heads: 1,
                prune: false,
                changes,
                tip: None,
            },
        )))),
    }
}

fn applied(result: Outcome) -> Event {
    Event::OperationApplied {
        ask: 2,
        key: "1".into(),
        result: Ok(result),
    }
}

#[test]
fn one_click_never_replaces_a_pending_review_or_reuses_a_contact() {
    let mut state = selected();
    let review = Event::Preview {
        ask: 3,
        key: "1".into(),
        owner: "owner".into(),
        roots: roots(1),
        request: Preview::Contact(GitContactRequest {
            purpose: GitContactPurpose::Fetch,
            direction: GitDirection::Fetch,
            access: GitAccess::Anonymous,
            name: "b".into(),
            version: "v".into(),
            attempt: 1,
        }),
    };
    step(&mut state, review.clone());
    assert_eq!(
        step(&mut state, start(2, "a")),
        [Effect::Answer(2, Err(GitFailure::Busy))]
    );
    assert_eq!(state.selected.unwrap().planner.pending, Some(3));

    let mut state = selected();
    assert_eq!(
        step(&mut state, start(2, "foreign")),
        [Effect::Answer(2, Err(GitFailure::Stale))]
    );
    assert!(
        matches!(step(&mut state,start(2,"a")).as_slice(),[Effect::InspectContact{plan,..}] if plan.name=="a")
    );
    assert_eq!(
        step(&mut state, review),
        [Effect::Answer(3, Err(GitFailure::Busy))]
    );
    assert_eq!(
        step(&mut state, start(4, "a")),
        [Effect::Answer(4, Err(GitFailure::Stale))]
    );
    assert!(matches!(step(&mut state,inspected("a",false)).as_slice(),
        [Effect::StopPlan,Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==Outcome::Empty && r.updated==0 && r.fetched==["a"]));
}

fn confirmed(token: &str) -> Event {
    Event::StartPlan {
        ask: 5,
        key: "1".into(),
        owner: "owner".into(),
        roots: roots(1),
        request: wire::GitStartRequest {
            id: "review".into(),
            token: token.into(),
        },
    }
}

#[test]
fn closing_branch_preview_allows_sync_but_only_a_valid_click_retires_the_grant() {
    let mut state = selected();
    let branch = wire::GitBranchPlan {
        scope: "1".into(),
        version: "v".into(),
        token: "switch".into(),
        action: wire::GitBranchAction::Switch,
        head: Some("a".repeat(40)),
        target: "b".repeat(40),
        reference: Some("refs/heads/topic".into()),
        branch: Some("main".into()),
        evidence: "local".into(),
    };
    let preview = Event::Preview {
        ask: 3,
        owner: "owner".into(),
        key: "1".into(),
        roots: roots(1),
        request: Preview::Branch(wire::GitBranchRequest {
            version: branch.version.clone(),
            action: branch.action.clone(),
            target: branch.target.clone(),
            reference: branch.reference.clone(),
            attempt: 1,
        }),
    };
    step(&mut state, preview);
    step(
        &mut state,
        Event::ReadFinished {
            ask: 3,
            key: "1".into(),
            roots: roots(1),
            result: Ok(Observed::Approved(Approval::Branch(Arc::new(branch)))),
        },
    );
    // Cancel closes the form locally. The domain only sees a catalog refresh.
    let offers = state
        .selected
        .as_ref()
        .unwrap()
        .sync
        .offers
        .clone()
        .unwrap();
    let catalog = Event::Catalog {
        ask: 4,
        key: "1".into(),
        owner: "owner".into(),
        roots: roots(1),
        catalog: Catalog::Sync {
            version: "v".into(),
            attempt: 1,
            preferences: preferences(),
        },
    };
    assert!(matches!(
        step(&mut state, catalog).as_slice(),
        [Effect::ReadCatalog { .. }]
    ));
    step(
        &mut state,
        Event::ReadFinished {
            ask: 4,
            key: "1".into(),
            roots: roots(1),
            result: Ok(Observed::SyncOptions(offers)),
        },
    );
    assert_eq!(
        step(&mut state, start(6, "foreign")),
        [Effect::Answer(6, Err(GitFailure::Stale))]
    );
    let mut writing = state.clone();
    assert!(matches!(
        step(&mut writing, confirmed("switch")).as_slice(),
        [Effect::RunOperation { .. }]
    ));
    assert_eq!(
        step(&mut writing, start(2, "a")),
        [Effect::Answer(2, Err(GitFailure::Busy))]
    );

    assert!(matches!(
        step(&mut state, start(2, "a")).as_slice(),
        [Effect::InspectContact { .. }]
    ));
    step(&mut state, inspected("a", false));
    assert_eq!(
        step(&mut state, confirmed("switch")),
        [Effect::Answer(5, Err(GitFailure::Stale))]
    );
}

#[test]
fn replacing_a_prepared_transfer_releases_it_before_the_new_inspection() {
    let mut state = selected();
    state.selected.as_mut().unwrap().planner.pending = Some(2);
    step(&mut state, inspected("a", true));
    assert!(matches!(step(&mut state,start(3,"b")).as_slice(),
        [Effect::StopPlan,Effect::InspectContact{plan,..}] if plan.name=="b"));
    assert_eq!(
        step(&mut state, confirmed("write")),
        [Effect::Answer(5, Err(GitFailure::Stale))]
    );
}

#[test]
fn a_cancelled_or_revoked_inspection_never_admits_a_late_write() {
    let mut state = selected();
    step(&mut state, cancel("a"));
    assert_eq!(
        step(&mut state, start(2, "a")),
        [Effect::Answer(2, Err(GitFailure::Stale))]
    );
    for event in [cancel("a"), Event::Revoke(None)] {
        let mut state = selected();
        step(&mut state, start(2, "a"));
        let effects = step(&mut state, event);
        assert!(effects.contains(&Effect::StopPlan));
        assert!(effects.iter().any(|e| matches!(
            e,
            Effect::Answer(2, Err(GitFailure::Revoked | GitFailure::RemoteCancelled))
        )));
        assert!(step(&mut state, inspected("a", true)).is_empty());
    }
}

#[test]
fn fetch_all_runs_serially_with_distinct_receipts_and_stops_on_uncertainty() {
    let mut state = selected();
    step(&mut state, start(2, "all"));
    assert!(
        matches!(step(&mut state,inspected("a",true)).as_slice(),[Effect::RunOperation {
        request: OperationWrite::Start { id, sync: Some(GitSyncReceipt::FetchAll { id: command, last: false }), .. }, ..
    }] if id=="write-a" && command=="receipt")
    );
    let mut unknown = state.clone();
    assert!(
        matches!(step(&mut unknown,applied(Outcome::Unknown)).as_slice(),
        [Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==Outcome::Unknown && r.fetched.is_empty())
    );
    let mut stopped = state.clone();
    assert!(step(&mut stopped, cancel("all")).is_empty());
    assert!(
        matches!(step(&mut stopped,applied(Outcome::Completed)).as_slice(),
        [Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==Outcome::Partial && r.fetched==["a"] && r.failure==Some(GitFailure::RemoteCancelled))
    );
    assert!(
        matches!(step(&mut state,applied(Outcome::Completed)).as_slice(),[Effect::InspectContact{plan,..}] if plan.name=="b")
    );
    assert!(
        matches!(step(&mut state,inspected("b",true)).as_slice(),[Effect::RunOperation {
        request: OperationWrite::Start { id, sync: Some(GitSyncReceipt::FetchAll { id: command, last: true }), .. }, ..
    }] if id=="write-b" && command=="receipt")
    );
    assert!(
        matches!(step(&mut state,applied(Outcome::Completed)).as_slice(),
        [Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==Outcome::Completed && r.updated==2 && r.fetched==["a","b"])
    );
}
