use super::*;
use keepdeck_discussions_api::{ReviewRound, Revision as Selected, ThreadAction};
use keepdeck_git_operations::{
    domain::{wire::GitTarget, Roots},
    infrastructure::GitOperations,
};

#[tokio::test]
async fn only_the_pinned_user_can_present_changed_work_and_mark_it_ready() {
    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let host = Host::with_root(
        dir.path(),
        FIRST,
        Forget::default().gate(),
        7,
        repo.to_str().unwrap(),
    );
    let roots = Roots {
        version: 1,
        live: host.lifecycle.borrow().value.live_roots().clone(),
    };
    let selected = GitTarget {
        workspace: ws(),
        instance: "ws-a#1".into(),
        assigned_at: 1,
        team: None,
    };
    let git = GitOperations::start(
        |_, _, _| unreachable!(),
        dir.path().join("operations"),
        |_, _, _, act| act(),
        move || roots.clone(),
        |_, _| None,
    );
    let owner = git.bind().unwrap();
    let key = git
        .discover(owner.clone(), selected, 1)
        .await
        .unwrap()
        .scope;
    let run = |scope: Option<ReviewAccess>, req: Request| {
        let file = opened(&repo);
        let mut work = target();
        work.resource.source = file.source().clone();
        work.presentation = file.presentation();
        let (ticket, _held) = host.db.approve(
            Caller::User {
                page: host.page(),
                scope: scope.map(Box::new),
            },
            work,
            req,
            deadline(),
        )?;
        let (checkout, selection) = working(&repo);
        let mut out = None;
        host.db
            .execute_git(ticket, checkout, selection, |answer| out = Some(answer))?;
        out.unwrap()
    };
    let scope = || git.review_access(owner.clone(), key.clone());
    let Reply::Draft(root) = run(Some(scope().await.unwrap()), create()).unwrap() else {
        panic!()
    };
    let uid = root.message.review_uid;
    run(
        Some(scope().await.unwrap()),
        Request::Publish {
            review_uid: uid.clone(),
            round: 1,
            key: "publish".into(),
            selected: vec![Selected {
                message_id: root.message.message_id,
                version: 1,
            }],
            recipients: vec![],
        },
    )
    .unwrap();
    fs::write(repo.join("a"), "next version\n").unwrap();
    let present = Request::Present {
        current: ReviewRound {
            review_uid: uid.clone(),
            number: 1,
        },
        key: "next".into(),
    };
    assert_eq!(run(None, present.clone()), Err(Failure::Denied));
    let Reply::Round(current) = run(Some(scope().await.unwrap()), present).unwrap() else {
        panic!()
    };
    assert_eq!(current.number, 2);
    let ready = Request::Transition {
        current,
        thread_id: root.thread_id,
        expected_version: 0,
        action: ThreadAction::Ready,
        key: "ready".into(),
    };
    let stale = scope().await.unwrap();
    let valid = scope().await.unwrap();
    run(Some(valid), ready.clone()).unwrap();
    git.revoke(owner);
    assert_eq!(run(Some(stale), ready), Err(Failure::Denied));
}
