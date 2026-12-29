use super::*;
use crate::{
    forgotten::testing::Forget,
    lifecycle::testing::{deck, ws},
};
use keepdeck_discussions_api::{anchor::Side, Resource};
use keepdeck_fsm_runtime::step;
use keepdeck_git::checkout::Checkout;
use keepdeck_git_operations::{
    domain::wire::{GitLocalRequest, GitLocalView},
    infrastructure::review::Selection,
};
use keepdeck_lifecycle::domain::{
    command::Revision,
    dir::Dir,
    ids::{AskId, AttemptId, CommandId, OpId},
    machine::{
        start::{StartDirectory, StartFacts, StartPane, StartWorkspace},
        update, Attempt, Event, Load,
    },
    model::StartIdle,
};
use keepdeck_pty_sessions::domain::{
    mode::SessionMode,
    sessions::{Phase, Row},
};
use std::{
    fs,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::Duration,
};

const FIRST: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";

struct Host {
    lifecycle: watch::Sender<At<State>>,
    sessions: watch::Sender<At<Sessions<Tag>>>,
    db: Discussions,
}

impl Host {
    fn open(path: &Path, uuid: &str, gate: Gate) -> Self {
        let pane = PaneId(1);
        let team = TeamId("team-r".into());
        let instance = "ws-a#1".to_string();
        let session = SessionId(7);
        let starts = StartFacts {
            seq: 1,
            deck_rev: Revision(1),
            active: None,
            catalog_ready: true,
            context_ready: true,
            workspaces: [(
                ws(),
                StartWorkspace {
                    instance: instance.clone(),
                    cwd: "/repo".into(),
                    assigned_at: Revision(1),
                    teams: [(
                        team.clone(),
                        StartDirectory {
                            cwd: "/repo".into(),
                            assigned_at: Revision(1),
                        },
                    )]
                    .into(),
                },
            )]
            .into(),
            panes: [(
                pane,
                StartPane {
                    assignment_uuid: Some(uuid.into()),
                    workspace: ws(),
                    instance,
                    team,
                    agent: "cli-a".into(),
                    available: true,
                    supports_resume: true,
                    remote: false,
                    cwd: Some(Dir::new("/repo")),
                    idle: StartIdle::Ready,
                    conversation: None,
                    bound: false,
                    input: 1,
                    size_epoch: 1,
                    plan: None,
                    slot: Slot::Live {
                        open: CommandId {
                            op: OpId(3),
                            index: 0,
                        },
                        session,
                    },
                },
            )]
            .into(),
        };
        let mut state = State::start(Vec::new());
        let _boot_effects = step(
            &mut state,
            Event::Handshake {
                ask: AskId(1),
                deck: deck(),
                load: Load::Loaded,
                starts: Some(starts),
            },
            update,
        );
        let attempt = AttemptId(8);
        let owner = LaunchOwner::Pane { pane };
        state.attempts.insert(
            attempt,
            Attempt {
                workspace: ws(),
                owner: owner.clone(),
                dir: None,
                by: None,
            },
        );
        let _session_effects = step(
            &mut state,
            Event::SessionAppeared {
                session,
                attempt: Some(attempt),
                owner: owner.clone(),
                dir: None,
            },
            update,
        );
        let mut rows = Sessions::new(Duration::ZERO);
        rows.rows.insert(
            session.0,
            Row {
                tag: Tag {
                    owner,
                    dir: None,
                    attempt,
                },
                phase: Phase::Live,
                secret: None,
                mode: SessionMode::Pane,
                served_on: false,
            },
        );
        let (lifecycle, states) = watch::channel(At {
            version: 1,
            value: state,
        });
        let (sessions, live) = watch::channel(At {
            version: 1,
            value: rows,
        });
        let db = Discussions::open(path.join("discussions.sqlite"), gate, states, live);
        Self {
            lifecycle,
            sessions,
            db,
        }
    }

    fn page(&self) -> u64 {
        self.lifecycle.borrow().value.page
    }

    fn user(&self, op: Request) -> (Ticket, Revocation) {
        self.db.user(self.page(), target(), op, deadline()).unwrap()
    }

    fn agent(&self, op: Request) -> (Ticket, Revocation) {
        self.db
            .agent(grant(), current(), target(), op, deadline())
            .unwrap()
    }

    fn run(&self, (ticket, _revocation): (Ticket, Revocation)) -> Result<Reply, Failure> {
        let mut reply = None;
        self.db
            .execute(Grant::Approved(Box::new(ticket)), |answer| {
                reply = Some(answer)
            })?;
        reply.unwrap()
    }
}

fn grant() -> ResourceGrant {
    ResourceGrant {
        pane: "pane-1".into(),
        session: 7,
        workspace: ws().0,
        instance: "ws-a#1".into(),
        team: "team-r".into(),
        role: "impl".into(),
        role_id: None,
        resource: "git".into(),
        generation: 1,
    }
}

fn current() -> Current {
    Arc::new(Mutex::new(Some(grant())))
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

fn target() -> Target {
    Target {
        resource: Resource {
            workspace: ws().0,
            instance: "ws-a#1".into(),
            source: keepdeck_discussions_api::Source::Git {
                repository: "repo".into(),
                worktree: "tree".into(),
            },
        },
        presentation: keepdeck_discussions_api::Presentation::Git {
            snapshot: "snapshot".into(),
        },
    }
}

fn create() -> Request {
    Request::Create {
        review_uid: None,
        anchor: None,
        key: "one".into(),
        body: "private".into(),
    }
}

#[test]
fn the_profile_returns_but_the_same_pane_with_a_new_assignment_cannot_read_the_old_draft() {
    let dir = tempfile::tempdir().unwrap();
    let open = |uuid| Host::open(dir.path(), uuid, Forget::default().gate());
    let host = open(FIRST);
    let Reply::Draft(agent) = host.run(host.agent(create())).unwrap() else {
        panic!()
    };
    let read = Request::Read {
        message: agent.message.clone(),
        version: None,
    };
    assert_eq!(host.run(host.user(read.clone())), Err(Failure::Missing));
    let user = host.run(host.user(create())).unwrap();
    assert_ne!(user, Reply::Draft(agent.clone()));
    drop(host);
    let restored = open(FIRST);
    assert_eq!(
        restored.run(restored.agent(read.clone())),
        Ok(Reply::Draft(agent))
    );
    drop(restored);
    let replaced = open(OTHER);
    assert_eq!(replaced.run(replaced.agent(read)), Err(Failure::Missing));
    assert_eq!(
        replaced.run(replaced.agent(Request::List)),
        Ok(Reply::Drafts(vec![]))
    );
    assert_eq!(replaced.run(replaced.user(create())), Ok(user));
}

#[test]
fn expired_cancelled_regranted_or_disconnected_callers_cannot_use_queued_work() {
    let dir = tempfile::tempdir().unwrap();
    let host = Host::open(dir.path(), FIRST, Forget::default().gate());
    assert!(host
        .db
        .user(host.page(), target(), create(), Instant::now())
        .is_err());
    let (ticket, cancel) = host.user(create());
    drop(cancel);
    assert_eq!(
        host.db
            .execute(Grant::Approved(Box::new(ticket)), |_| panic!()),
        Err(Failure::Denied)
    );
    let cell = current();
    let queued = host
        .db
        .agent(grant(), cell.clone(), target(), create(), deadline())
        .unwrap();
    *cell.lock().unwrap() = None;
    *cell.lock().unwrap() = Some(ResourceGrant {
        generation: 2,
        ..grant()
    });
    assert_eq!(host.run(queued), Err(Failure::Denied));
    let wrong = ResourceGrant {
        team: "team-b".into(),
        ..grant()
    };
    assert!(host
        .db
        .agent(
            wrong.clone(),
            Arc::new(Mutex::new(Some(wrong))),
            target(),
            create(),
            deadline()
        )
        .is_err());
    let mut stale = target();
    stale.resource.instance = "other".into();
    assert!(host
        .db
        .user(host.page(), stale, create(), deadline())
        .is_err());
    let agent = host.agent(create());
    host.sessions.send_modify(|rows| rows.value.rows.clear());
    assert_eq!(host.run(agent), Err(Failure::Denied));
    assert_eq!(
        host.run(host.user(Request::List)),
        Ok(Reply::Drafts(vec![]))
    );
    let user = host.user(create());
    host.lifecycle.send_modify(|at| at.value.page += 1);
    assert_eq!(host.run(user), Err(Failure::Denied));
}

#[test]
fn forgetting_is_repeatable_and_blocks_late_writes_even_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let forget = Forget::default();
    let host = Host::open(dir.path(), FIRST, forget.gate());
    host.run(host.user(create())).unwrap();
    host.run(host.agent(create())).unwrap();
    let late = host.agent(create());
    forget.forget("ws-a");
    host.db.forget("ws-a").unwrap();
    host.db.forget("ws-a").unwrap();
    assert_eq!(host.run(late), Err(Failure::Denied));
    drop(host);
    let host = Host::open(dir.path(), FIRST, Forget::default().gate());
    assert_eq!(
        host.run(host.user(Request::List)),
        Ok(Reply::Drafts(vec![]))
    );
    assert_eq!(
        host.run(host.agent(Request::List)),
        Ok(Reply::Drafts(vec![]))
    );
    drop(host);
    fs::write(dir.path().join("discussions.sqlite"), b"broken").unwrap();
    let broken = Host::open(dir.path(), FIRST, Forget::default().gate());
    assert!(broken.db.forget("ws-a").is_err());
}

#[test]
fn revocation_at_commit_rolls_back_and_at_delivery_suppresses_the_reply() {
    struct RefuseOnce(AtomicUsize, usize);
    impl crate::forgotten::Forgetting for RefuseOnce {
        fn forgotten(&self, _: &Source) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst) == self.1
        }
    }
    // Admission, inspection, commit, delivery.
    for stop in [2, 3] {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::open(
            dir.path(),
            FIRST,
            Gate::new(RefuseOnce(AtomicUsize::new(0), stop)),
        );
        let (ticket, _held) = host.user(create());
        assert_eq!(
            host.db
                .execute(Grant::Approved(Box::new(ticket)), |_| panic!()),
            Err(Failure::Denied)
        );
        let Reply::Drafts(saved) = host.run(host.user(Request::List)).unwrap() else {
            panic!()
        };
        assert_eq!(saved.len(), usize::from(stop == 3));
        if stop == 3 {
            assert_eq!(
                host.run(host.user(create())),
                Ok(Reply::Draft(saved[0].clone()))
            );
        }
    }
}

#[test]
fn git_rechecks_the_file_and_selection_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("work");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        assert!(Command::new("git")
            .current_dir(&repo)
            .env("HOME", dir.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TEMPLATE_DIR", "")
            .args(args)
            .status()
            .unwrap()
            .success())
    };
    git(&["init", "-q"]);
    fs::write(repo.join("a"), "before\n").unwrap();
    git(&["add", "a"]);
    git(&[
        "-c",
        "user.name=test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "-qm",
        "initial",
    ]);
    fs::write(repo.join("a"), "after\n").unwrap();
    let file = || {
        let checkout = Checkout::open(&repo).unwrap();
        let version = keepdeck_git::snapshot::read_for_index(&checkout)
            .unwrap()
            .version;
        ReviewFile::open(
            checkout,
            Selection::Local(GitLocalRequest {
                version,
                attempt: 1,
                index: 0,
                view: GitLocalView::Working,
            }),
            &AtomicBool::new(false),
        )
        .unwrap()
    };
    let host = Host::open(dir.path(), FIRST, Forget::default().gate());
    let first = file();
    let mut target = target();
    target.resource.source = first.source().clone();
    target.presentation = first.presentation();
    let anchor = first
        .capture(&target.presentation, Side::After, 0..1)
        .unwrap();
    let approve = |anchor| {
        host.db
            .user(
                host.page(),
                target.clone(),
                Request::Create {
                    review_uid: None,
                    anchor: Some(anchor),
                    key: "selected".into(),
                    body: "comment".into(),
                },
                deadline(),
            )
            .unwrap()
    };
    let mut false_anchor = anchor.clone();
    let Anchor::GitV1(line) = &mut false_anchor else {
        panic!()
    };
    line.excerpt.quote = "wrong".into();
    let (bad, _held) = approve(false_anchor);
    assert_eq!(
        host.db.execute_git(bad, &file(), |_| panic!()),
        Err(Failure::Denied)
    );
    let (valid, _held) = approve(anchor.clone());
    let mut delivered = false;
    host.db
        .execute_git(valid, &file(), |answer| {
            delivered = matches!(answer, Ok(Reply::Draft(_)))
        })
        .unwrap();
    assert!(delivered);
    let (stale, _held) = approve(anchor);
    fs::write(repo.join("a"), "different\n").unwrap();
    assert_eq!(
        host.db.execute_git(stale, &file(), |_| panic!()),
        Err(Failure::Denied)
    );
}
