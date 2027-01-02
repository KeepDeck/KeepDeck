use super::*;
use crate::{
    forgotten::testing::Forget,
    lifecycle::testing::{attached, deck, test_project_id},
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
        start::{StartDirectory, StartFacts, StartPane, StartProject},
        update, Attempt, Event, Load,
    },
    model::StartIdle,
    world::TeamAtFacts,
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

mod compare;
mod mcp;
mod notices;
mod pinned;
mod recipients;
mod talk;

const FIRST: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";

struct Host {
    lifecycle: watch::Sender<At<State>>,
    sessions: watch::Sender<At<Sessions<Tag>>>,
    db: Discussions,
}

impl Host {
    fn open(path: &Path, uuid: &str, gate: Gate) -> Self {
        Self::with_session(path, uuid, gate, 7)
    }

    fn with_session(path: &Path, uuid: &str, gate: Gate, id: u64) -> Self {
        Self::with_root(path, uuid, gate, id, "/repo")
    }

    fn with_root(path: &Path, uuid: &str, gate: Gate, id: u64, root: &str) -> Self {
        Self::with_members(path, gate, root, &[(1, id, uuid)])
    }

    /// Live members of one team, each a pane, its session and its assignment.
    fn with_members(path: &Path, gate: Gate, root: &str, members: &[(u64, u64, &str)]) -> Self {
        let team = TeamId("team-r".into());
        let instance = "ws-a#1".to_string();
        let starts = StartFacts {
            seq: 1,
            deck_rev: Revision(1),
            active: None,
            catalog_ready: true,
            context_ready: true,
            projects: [(
                test_project_id(),
                StartProject {
                    archived: None,
                    instance: instance.clone(),
                    folders: attached(root, 1),
                    assigned_at: Revision(1),
                    teams: [(
                        team.clone(),
                        StartDirectory {
                            cwd: root.into(),
                            assigned_at: Revision(1),
                            source: None,
                        },
                    )]
                    .into(),
                },
            )]
            .into(),
            panes: members
                .iter()
                .map(|&(pane, session, uuid)| {
                    let seat = StartPane {
                        choice: None,
                        assignment_uuid: Some(uuid.into()),
                        project: test_project_id(),
                        instance: instance.clone(),
                        team: team.clone(),
                        agent: "cli-a".into(),
                        available: true,
                        supports_resume: true,
                        remote: false,
                        cwd: Some(Dir::new(root)),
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
                            session: SessionId(session),
                        },
                    };
                    (PaneId(pane), seat)
                })
                .collect(),
        };
        let mut project = deck();
        project.projects[0].folders[0].path = Dir::new(root);
        project.projects[0].teams[0].at = TeamAtFacts::Attached {
            cwd: Dir::new(root),
            branch: None,
        };
        let mut state = State::start(Vec::new());
        let _boot_effects = step(
            &mut state,
            Event::Handshake {
                ask: AskId(1),
                deck: project,
                load: Load::Loaded,
                starts: Some(starts),
            },
            update,
        );
        let mut rows = Sessions::new(Duration::ZERO);
        for &(pane, session, _) in members {
            let attempt = AttemptId(session + 1);
            let owner = LaunchOwner::Pane { pane: PaneId(pane) };
            state.attempts.insert(
                attempt,
                Attempt {
                    project: test_project_id(),
                    owner: owner.clone(),
                    dir: None,
                    by: None,
                },
            );
            let _session_effects = step(
                &mut state,
                Event::SessionAppeared {
                    session: SessionId(session),
                    attempt: Some(attempt),
                    owner: owner.clone(),
                    dir: None,
                },
                update,
            );
            rows.rows.insert(
                session,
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
        }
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
            .execute(fixture_grant(ticket), |answer| reply = Some(answer))?;
        reply.unwrap()
    }
}

fn fixture_grant(ticket: Ticket) -> Grant {
    Grant::Approved(Box::new(ticket), Box::new(|_, _, _| Some(())), None)
}

fn grant() -> ResourceGrant {
    ResourceGrant {
        pane: "pane-1".into(),
        session: 7,
        project: test_project_id().0,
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
            project: test_project_id().0,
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
        review: None,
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
        replaced.run(replaced.agent(Request::List { before: None })),
        Ok(Reply::Drafts {
            items: vec![],
            before: None
        })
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
        host.db.execute(fixture_grant(ticket), |_| panic!()),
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
        host.run(host.user(Request::List { before: None })),
        Ok(Reply::Drafts {
            items: vec![],
            before: None
        })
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
        host.run(host.user(Request::List { before: None })),
        Ok(Reply::Drafts {
            items: vec![],
            before: None
        })
    );
    assert_eq!(
        host.run(host.agent(Request::List { before: None })),
        Ok(Reply::Drafts {
            items: vec![],
            before: None
        })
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
    // Admission, then each authority check brackets the source read.
    for stop in [4, 6] {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::open(
            dir.path(),
            FIRST,
            Gate::new(RefuseOnce(AtomicUsize::new(0), stop)),
        );
        let (ticket, _held) = host.user(create());
        assert_eq!(
            host.db.execute(fixture_grant(ticket), |_| panic!()),
            Err(Failure::Denied)
        );
        let Reply::Drafts {
            items: saved,
            before: None,
        } = host.run(host.user(Request::List { before: None })).unwrap()
        else {
            panic!()
        };
        assert_eq!(saved.len(), usize::from(stop == 6));
        if stop == 6 {
            assert_eq!(
                host.run(host.user(create())),
                Ok(Reply::Draft(saved[0].clone()))
            );
        }
    }
}

fn working_repo(dir: &Path) -> PathBuf {
    let repo = dir.join("work");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        assert!(Command::new("git")
            .current_dir(&repo)
            .env("HOME", dir)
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
    repo
}

fn working(repo: &Path) -> (Checkout, Selection) {
    let checkout = Checkout::open(repo).unwrap();
    let version = keepdeck_git::snapshot::read_for_index(&checkout)
        .unwrap()
        .version;
    (
        checkout,
        Selection::Local(GitLocalRequest {
            version,
            attempt: 1,
            index: 0,
            view: GitLocalView::Working,
        }),
    )
}

fn opened(repo: &Path) -> ReviewFile {
    let (checkout, selection) = working(repo);
    ReviewFile::open(checkout, selection, &AtomicBool::new(false)).unwrap()
}

#[test]
fn git_rechecks_the_file_and_selection_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let host = Host::open(dir.path(), FIRST, Forget::default().gate());
    let first = opened(&repo);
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
                    review: None,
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
    let (checkout, selection) = working(&repo);
    assert_eq!(
        host.db
            .execute_git(bad, checkout, selection, None, |_| panic!()),
        Err(Failure::Denied)
    );
    let (valid, _held) = approve(anchor.clone());
    let (checkout, selection) = working(&repo);
    let mut delivered = false;
    host.db
        .execute_git(valid, checkout, selection, None, |answer| {
            delivered = matches!(answer, Ok(Reply::Draft(_)))
        })
        .unwrap();
    assert!(delivered);
    let (stale, _held) = approve(anchor);
    fs::write(repo.join("a"), "different\n").unwrap();
    let (checkout, selection) = working(&repo);
    assert_eq!(
        host.db
            .execute_git(stale, checkout, selection, None, |_| panic!()),
        Err(Failure::Denied)
    );
}

#[test]
fn an_open_file_does_not_let_a_revoked_agent_save() {
    use keepdeck_git::compare::shelf::Shelf;
    use keepdeck_git_operations::infrastructure::review::{branch, Pair};

    let dir = tempfile::tempdir().unwrap();
    let repo = compare::Repo::new(dir.path(), 0);
    let host = Host::open(dir.path(), FIRST, Forget::default().gate());
    // A file of two exact commits, which each gate renews without its list.
    let active = AtomicBool::new(false);
    let checkout = || Checkout::open(&repo.dir).unwrap();
    let source = branch(checkout(), "refs/heads/base", &active).unwrap();
    let pair = Pair::new(Arc::new(source)).unwrap();
    let shelf = Shelf::new(Arc::default());
    let files = pair.files(&shelf, &|| false, &active, || Ok(checkout()));
    let listed = Arc::new(files.unwrap().get(0).unwrap().unwrap());
    let file = Rc::new(pair.file(&checkout(), &listed, &active).unwrap());
    shelf.close();
    let mut target = target();
    target.resource.source = file.source().clone();
    target.presentation = file.presentation();
    let anchor = file
        .capture(&target.presentation, Side::After, 0..1)
        .unwrap();
    let save = |key: &str, revoke: bool| {
        let current = current();
        let request = Request::Create {
            review: None,
            anchor: Some(anchor.clone()),
            key: key.into(),
            body: "comment".into(),
        };
        let agent = host.db.agent(
            grant(),
            current.clone(),
            target.clone(),
            request,
            deadline(),
        );
        let (ticket, _held) = agent.unwrap();
        if revoke {
            current.lock().unwrap().take();
        }
        let selection = Selection::Recorded {
            source: pair.source().clone(),
            file: Some(listed.clone()),
            latest: false,
        };
        let mut reply = None;
        host.db.execute_git(
            ticket,
            checkout(),
            selection,
            Some(file.clone()),
            |answer| reply = Some(answer),
        )?;
        reply.unwrap()
    };
    assert!(matches!(save("live", false), Ok(Reply::Draft(_))));
    assert_eq!(save("revoked", true), Err(Failure::Denied));
}

#[test]
fn a_git_change_before_commit_rejects_the_batch_and_after_commit_only_blocks_delivery() {
    // Change the real working file just before a chosen source read.
    struct Change {
        path: PathBuf,
        after: Arc<AtomicUsize>,
    }
    impl crate::forgotten::Forgetting for Change {
        fn forgotten(&self, _: &Source) -> bool {
            if self
                .after
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                == Ok(1)
            {
                fs::write(&self.path, "different\n").unwrap();
            }
            false
        }
    }

    for (before_read, committed) in [(3, false), (5, true)] {
        let dir = tempfile::tempdir().unwrap();
        let repo = working_repo(dir.path());
        let after = Arc::new(AtomicUsize::new(0));
        let host = Host::open(
            dir.path(),
            FIRST,
            Gate::new(Change {
                path: repo.join("a"),
                after: after.clone(),
            }),
        );
        let file = opened(&repo);
        let mut target = target();
        target.resource.source = file.source().clone();
        target.presentation = file.presentation();
        let approve = |req| {
            host.db
                .user(host.page(), target.clone(), req, deadline())
                .unwrap()
        };
        let Reply::Draft(saved) = host.run(approve(create())).unwrap() else {
            panic!()
        };
        let uid = saved.message.review_uid;
        let batch = Request::Publish {
            review_uid: uid.clone(),
            round: saved.round,
            key: "publish".into(),
            message: None,
            recipients: vec![],
            selected: vec![keepdeck_discussions_api::Revision {
                message_id: saved.message.message_id,
                version: saved.version,
            }],
        };
        let (ticket, _held) = approve(batch.clone());
        let (checkout, selection) = working(&repo);
        after.store(before_read, Ordering::SeqCst);
        assert_eq!(
            host.db
                .execute_git(ticket, checkout, selection, None, |_| panic!()),
            Err(Failure::Denied)
        );

        fs::write(repo.join("a"), "after\n").unwrap();
        let read = || {
            host.db
                .agent(
                    grant(),
                    current(),
                    target.clone(),
                    Request::Published {
                        review_uid: uid.clone(),
                    },
                    deadline(),
                )
                .unwrap()
        };
        let previous = host.run(read());
        if !committed {
            assert_eq!(previous, Err(Failure::Missing));
        }
        let (ticket, _held) = approve(batch);
        let (checkout, selection) = working(&repo);
        let mut receipt = None;
        host.db
            .execute_git(ticket, checkout, selection, None, |reply| {
                receipt = Some(reply.unwrap())
            })
            .unwrap();
        let Some(Reply::Publication { receipt, .. }) = receipt else {
            panic!()
        };
        let (ticket, _held) = read();
        let (checkout, selection) = working(&repo);
        let mut reply = None;
        host.db
            .execute_git(ticket, checkout, selection, None, |answer| {
                reply = Some(answer.unwrap())
            })
            .unwrap();
        if committed {
            assert_eq!(previous.as_ref().unwrap(), reply.as_ref().unwrap());
        }
        let Some(Reply::Published { number, messages }) = reply else {
            panic!()
        };
        assert_eq!(number, 1);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].publication_id, receipt.id);
    }
}

#[test]
fn the_storage_page_cannot_be_substituted_and_only_aggregates_cross_the_wire() {
    use keepdeck_discussions_api::{StorageLimits, StorageRequest};
    let home = tempfile::tempdir().unwrap();
    let host = Host::open(home.path(), FIRST, Forget::default().gate());
    host.run(host.agent(create())).unwrap();
    let page = host.page();
    let read = || Grant::Storage {
        page,
        operation: Operation::Storage(StorageRequest::Read),
        deadline: deadline(),
    };
    let mut report = None;
    host.db
        .execute(read(), |answer| report = Some(answer.unwrap()))
        .unwrap();
    let Some(Reply::Storage(report)) = report else {
        panic!()
    };
    let wire = serde_json::to_value(&report).unwrap();
    assert_eq!(wire["projects"][0]["project"], test_project_id().0);
    assert_eq!(wire["limits"]["projectMib"], 128);
    assert_eq!(wire["limits"]["profileMib"], 512);
    for hidden in [FIRST, "private", "checkout", "snapshot", "ws-a#1"] {
        assert!(!wire.to_string().contains(hidden));
    }
    let stale = Grant::Storage {
        page,
        deadline: deadline(),
        operation: Operation::Storage(StorageRequest::Set {
            version: report.version,
            limits: StorageLimits {
                project_mib: 1,
                profile_mib: 1,
            },
        }),
    };
    host.lifecycle.send_modify(|at| at.value.page += 1);
    assert_eq!(host.db.execute(stale, |_| panic!()), Err(Failure::Denied));
    assert_eq!(host.db.execute(read(), |_| panic!()), Err(Failure::Denied));
}

#[test]
fn storage_hides_a_closed_project_while_its_cleanup_is_pending() {
    use keepdeck_discussions_api::{StorageLimits, StorageRequest};
    use keepdeck_lifecycle::domain::journal::{Entry, Target, Work};

    let home = tempfile::tempdir().unwrap();
    let host = Host::open(home.path(), FIRST, Forget::default().gate());
    host.run(host.agent(create())).unwrap();
    let storage = |request| {
        let grant = Grant::Storage {
            page: host.page(),
            operation: Operation::Storage(request),
            deadline: deadline(),
        };
        let mut reply = None;
        host.db
            .execute(grant, |answer| reply = Some(answer.unwrap()))
            .unwrap();
        let Some(Reply::Storage(report)) = reply else {
            panic!()
        };
        report
    };
    let before = storage(StorageRequest::Read);
    assert_eq!(before.projects[0].project, test_project_id().0);
    assert!(before.profile.used > 0);

    // Recover a journaled close without running the pending cleanup.
    host.lifecycle.send_modify(|at| {
        at.value = State::start(vec![Entry {
            op: OpId(9),
            project: test_project_id(),
            work: Work::Close {
                progress: Default::default(),
                target: Target::Project,
                teams: vec![TeamId("team-r".into())],
                panes: vec![PaneId(1)],
                consent: Default::default(),
                removals: vec![],
                space: None,
            },
            joined: vec![],
            commands: vec![],
            done: vec![],
        }]);
    });
    let pending = storage(StorageRequest::Read);
    assert!(pending.projects.is_empty());
    assert_eq!(pending.profile.used, before.profile.used);
    let saved = storage(StorageRequest::Set {
        version: pending.version,
        limits: StorageLimits {
            project_mib: 256,
            profile_mib: 512,
        },
    });
    assert!(saved.projects.is_empty());
    assert_eq!(saved.profile.used, before.profile.used);

    host.db.forget(&test_project_id().0).unwrap();
    let after = storage(StorageRequest::Read);
    assert!(after.projects.is_empty());
    assert!(after.profile.used < before.profile.used);
}
