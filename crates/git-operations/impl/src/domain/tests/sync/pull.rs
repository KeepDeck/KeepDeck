use super::*;
use crate::domain::sync::{Branch, Direct, Inspection, Upstream};
use wire::{
    GitIntegrationKind as Kind, GitIntegrationPlan, GitRelation as Relation,
    GitSyncStrategy as Strategy,
};

fn pulling(strategy: Strategy) -> State {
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
    let branch = Branch {
        name: "local".into(),
        head: "b".repeat(40),
        push_remote: None,
        upstream: Some(Upstream {
            remote: "a".into(),
            reference: "refs/heads/main".into(),
            tracking: "refs/remotes/a/main".into(),
            present: true,
        }),
    };
    let mut ids = ["pull", "integrate"].into_iter();
    offers.pull(
        &GitSyncPreferences {
            pull: strategy,
            ..preferences()
        },
        &branch,
        || ids.next().unwrap().into(),
    );
    assert!(matches!(step(&mut state,start(2,"pull")).as_slice(),
        [Effect::InspectContact{inspection:Inspection::Direct(Direct::Fetch{more:true}),plan,..}]
            if matches!(&plan.purpose,GitContactPurpose::Pull{reference} if reference=="refs/heads/main")));
    state
}

fn download(changed: bool) -> Event {
    let mut event = inspected("a", changed);
    let Event::ReadFinished {
        result: Ok(Observed::Approved(Approval::Fetch(p))),
        ..
    } = &mut event
    else {
        unreachable!()
    };
    Arc::make_mut(p).tip = Some("a".repeat(40));
    event
}

fn preview(kind: Kind, relation: Relation) -> GitIntegrationPlan {
    GitIntegrationPlan {
        scope: "1".into(),
        version: "after".into(),
        token: "local".into(),
        kind,
        head: "b".repeat(40),
        branch: "local".into(),
        target: "a".repeat(40),
        reference: Some("refs/remotes/a/main".into()),
        relation,
        published: false,
        commits: vec![],
        rewrite: None,
        mainline: None,
    }
}

fn reviewed(plan: GitIntegrationPlan) -> Event {
    Event::ReadFinished {
        ask: 2,
        key: "1".into(),
        roots: roots(1),
        result: Ok(Observed::Approved(Approval::Integration(Arc::new(plan)))),
    }
}

fn after_fetch(strategy: Strategy) -> State {
    let mut state = pulling(strategy);
    assert!(matches!(step(&mut state,download(true)).as_slice(),
       [Effect::RunOperation{request:OperationWrite::Start{id,plan:Approval::Fetch(_),
           sync:Some(GitSyncReceipt::Pull{id:command})},..}] if id=="write-a" && command=="receipt"));
    assert!(
        matches!(step(&mut state,applied(Outcome::Completed)).as_slice(),
       [Effect::InspectContact{inspection:Inspection::Integrate{kind},..}]
         if (*kind==Kind::Rebase)==(strategy==Strategy::Rebase))
    );
    state
}

fn partial(effects: Vec<Effect>, reason: GitFailure) {
    assert!(
        matches!(effects.as_slice(),
        [Effect::StopPlan,Effect::Answer(2,Ok(Observed::Synced(r)))]
         if r.outcome==Outcome::Partial && r.failure==Some(reason) && r.updated==1 && r.fetched==["a"]),
        "{effects:?}"
    );
}

#[test]
fn unchanged_tracking_can_still_fast_forward_but_a_missing_tip_cannot() {
    let mut state = pulling(Strategy::FfOnly);
    assert_eq!(
        step(&mut state.clone(), inspected("a", false)),
        [
            Effect::StopPlan,
            Effect::Answer(2, Err(GitFailure::RemoteMissing))
        ]
    );
    assert!(matches!(
        step(&mut state, download(false)).as_slice(),
        [
            Effect::StopPlan,
            Effect::InspectContact {
                inspection: Inspection::Integrate { kind: Kind::Merge },
                ..
            }
        ]
    ));
    assert!(
        matches!(step(&mut state,reviewed(preview(Kind::Merge,Relation::FastForward))).as_slice(),
        [Effect::StopPlan,Effect::RunOperation{request:OperationWrite::Start{id,plan:Approval::Integration(_),
           sync:Some(GitSyncReceipt::Pull{id:command})},..}] if id=="integrate" && command=="receipt")
    );
    assert!(
        matches!(step(&mut state,applied(Outcome::Completed)).as_slice(),
        [Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==Outcome::Completed && r.updated==0 && r.fetched==["a"])
    );
    let mut state = after_fetch(Strategy::FfOnly);
    assert!(
        matches!(step(&mut state,reviewed(preview(Kind::Merge,Relation::Current))).as_slice(),
        [Effect::StopPlan,Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==Outcome::Empty && r.updated==1)
    );
}

#[test]
fn only_an_explicit_allowed_strategy_can_integrate_diverged_history() {
    let mut state = after_fetch(Strategy::FfOnly);
    partial(
        step(
            &mut state,
            reviewed(preview(Kind::Merge, Relation::Diverged)),
        ),
        GitFailure::PullDiverged,
    );
    let mut state = after_fetch(Strategy::Rebase);
    let published = GitIntegrationPlan {
        published: true,
        ..preview(Kind::Rebase, Relation::Diverged)
    };
    partial(
        step(&mut state, reviewed(published)),
        GitFailure::PullPublished,
    );
    for (strategy, kind) in [
        (Strategy::Merge, Kind::Merge),
        (Strategy::Rebase, Kind::Rebase),
    ] {
        let mut state = after_fetch(strategy);
        assert!(
            matches!(step(&mut state,reviewed(preview(kind,Relation::Diverged))).as_slice(),
            [Effect::StopPlan,Effect::RunOperation{request:OperationWrite::Start{id,..},..}] if id=="integrate")
        );
        assert!(
            matches!(step(&mut state,applied(Outcome::Conflict)).as_slice(),
            [Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==Outcome::Conflict && r.fetched==["a"])
        );
    }
}

#[test]
fn after_fetch_no_late_or_redirected_plan_can_write_the_checkout() {
    let state = after_fetch(Strategy::Merge);
    let plan = preview(Kind::Merge, Relation::FastForward);
    for wrong in [
        GitIntegrationPlan {
            head: "c".repeat(40),
            ..plan.clone()
        },
        GitIntegrationPlan {
            target: "c".repeat(40),
            ..plan.clone()
        },
        GitIntegrationPlan {
            branch: "other".into(),
            ..plan.clone()
        },
        GitIntegrationPlan {
            kind: Kind::Rebase,
            ..plan.clone()
        },
    ] {
        partial(step(&mut state.clone(), reviewed(wrong)), GitFailure::Stale);
    }
    let mut pending = state;
    partial(
        step(&mut pending, cancel("pull")),
        GitFailure::RemoteCancelled,
    );
    assert!(step(&mut pending, reviewed(plan)).is_empty());
    let mut writing = pulling(Strategy::Merge);
    step(&mut writing, download(true));
    step(&mut writing, Event::Revoke(None));
    assert!(
        matches!(step(&mut writing,applied(Outcome::Completed)).as_slice(),
        [Effect::Answer(2,Ok(Observed::Synced(r)))] if r.outcome==Outcome::Partial && r.failure==Some(GitFailure::Revoked))
    );
}
