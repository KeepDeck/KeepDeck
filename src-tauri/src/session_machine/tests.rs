//! The sessions machine with real processes, a real lifecycle machine and its
//! admission: a launch needs a permit, the start boundary holds, a stop by id
//! answers once the session is over, and the lifecycle machine hears of each
//! session appearing and ending.

use super::{link, OpenError, SessionMachine, Stopped};
use crate::lifecycle::{AppDoors, Lifecycle};
use crate::rpc_child::managed_tests::AnyScreen;
use crate::service_client::testing;
use keepdeck_fsm_runtime::request::Response;
use keepdeck_lifecycle::infrastructure::requester::Requester;
use crate::terminal_core::recording::RecordingWindow;
use crate::terminal_core::tests::NoClipboard;
use crate::terminal_core::TerminalCore;
use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle::domain::ids::{PaneId, PermitId, TeamId, WorkspaceId};
use keepdeck_lifecycle::domain::machine::{Event, LaunchOwner, LeaseAsk, Load};
use keepdeck_lifecycle::domain::model::{Answer, Refusal};
use keepdeck_lifecycle::domain::world::{DeckFacts, PaneFacts, TeamAtFacts, TeamFacts, WorkspaceFacts};
use keepdeck_lifecycle_api::{ModelChoice, SessionId};
use keepdeck_pty_sessions::domain::mode::{Refused, SessionMode, Writer};
use keepdeck_pty_sessions::domain::screens::Screens;
use keepdeck_pty_sessions::domain::sessions::{Event as SessionEventIn, STOP_GRACE};
use keepdeck_pty_sessions::domain::wire::{ChoiceFault, ModelDelivery, Readiness, SessionEvent, SharedService, SpawnSpec, Via};
use keepdeck_pty_sessions::infrastructure::boundary::NotStarted;
use keepdeck_pty_sessions::infrastructure::sessions::NotDriven;
use std::sync::Arc;
use std::time::Duration;

pub(crate) fn ws() -> WorkspaceId {
    WorkspaceId("ws-a".into())
}

/// The home a copy on `home` would own.
fn claimed(home: &std::path::Path) -> crate::single::Owned {
    let crate::single::Admission::This(owned) = crate::single::enter(home) else { panic!("a free home") };
    owned
}

fn deck(cwd: &str) -> DeckFacts {
    DeckFacts {
        workspaces: vec![WorkspaceFacts {
            folders: None,
            mark: None,
            id: ws(),
            name: "app".into(),
            cwd: Dir::new(cwd),
            worktree_base: None,
            archived: false,
            archiving: false,
            repo: None,
            teams: vec![TeamFacts { common: None, id: TeamId("team-r".into()), at: TeamAtFacts::Attached { cwd: Dir::new(cwd), branch: None } }],
            panes: vec![
                PaneFacts { start: None, id: PaneId(1), team: TeamId("team-r".into()), remote: false, suspended: false },
                PaneFacts { start: None, id: PaneId(2), team: TeamId("team-r".into()), remote: false, suspended: false },
            ],
        }],
    }
}

/// The stores' doors, with nothing behind them to clean.
struct NoStores;

impl crate::lifecycle::StoreDoors for NoStores {
    fn disarm(&self, _dir: &Dir) -> Result<(), String> {
        Ok(())
    }
    fn forget(&self, _workspace: &WorkspaceId) -> Result<(), String> {
        Ok(())
    }
    fn retain(&self, _workspaces: &[WorkspaceId]) -> Result<(), String> {
        Ok(())
    }
    fn discard(&self, _plugin: &str, _paths: &[String]) -> Result<(), String> {
        Ok(())
    }
}

pub(crate) struct Rig {
    pub(crate) sessions: SessionMachine,
    pub(crate) lifecycle: Lifecycle,
    cwd: String,
    _journal: tempfile::TempDir,
    _work: tempfile::TempDir,
}

/// The app's terminal core, as the spawn door is handed it: no page has
/// claimed its terminals.
fn core(sessions: &SessionMachine) -> Arc<TerminalCore> {
    let window = Box::new(RecordingWindow::new(|_| ()));
    Arc::new(TerminalCore::new(
        sessions.clone(),
        Arc::new(NoClipboard),
        window,
        Box::new(|_| ()),
    ))
}

async fn rig() -> Rig {
    rig_stopping_after(STOP_GRACE).await
}

/// The same, a session asked to stop given `grace` before it is made to.
async fn rig_stopping_after(grace: Duration) -> Rig {
    rig_with(grace, |_| |_, _| {}).await
}

/// The same, `pane_over` of its lifecycle told of each pane's end.
pub(crate) async fn rig_told<F: Fn(PaneId, bool) + Send + 'static>(pane_over: impl FnOnce(Requester) -> F) -> Rig {
    rig_with(STOP_GRACE, pane_over).await
}

async fn rig_with<F: Fn(PaneId, bool) + Send + 'static>(grace: Duration, pane_over: impl FnOnce(Requester) -> F) -> Rig {
    let journal = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let cwd = work.path().to_string_lossy().into_owned();
    let sessions = SessionMachine::start(grace);
    let doors = AppDoors::new(sessions.clone(), crate::worktree::RepoLocks::default(), Arc::new(NoStores));
    let lifecycle = Lifecycle::start(Arc::new(doors), claimed(journal.path()));
    link(&sessions, lifecycle.requester(), pane_over(lifecycle.requester()), |_| {});
    let response = lifecycle.requester().request(|ask| Event::Handshake { ask, deck: deck(&cwd), load: Load::Loaded, starts: None }).await;
    assert!(matches!(response, Response::Replied(Answer::Booted { .. })), "{response:?}");
    Rig { sessions, lifecycle, cwd, _journal: journal, _work: work }
}

impl Rig {
    pub(crate) fn lifecycle(&self) -> Requester {
        self.lifecycle.requester()
    }

    pub(crate) async fn permit(&self, pane: u64) -> PermitId {
        let lease = LeaseAsk::Launch { workspace: ws(), owner: LaunchOwner::Pane { pane: PaneId(pane) }, dir: Some(Dir::new(&self.cwd)) };
        match self.lifecycle().request(|ask| Event::Lease { ask, lease }).await {
            Response::Replied(Answer::Leased { permit }) => permit,
            other => panic!("no permit: {other:?}"),
        }
    }

    fn spec(&self, script: &str) -> SpawnSpec {
        SpawnSpec {
            service: None,
            command: Some("/bin/sh".into()),
            args: vec!["-c".into(), script.into()],
            env: Vec::new(),
            env_defaults: Vec::new(),
            cwd: Some(self.cwd.clone()),
            cols: 80,
            rows: 24,
            secret: None,
            mode: SessionMode::Bytes,
            model_choice: None,
            model_delivery: None,
        }
    }

    async fn open(&self, permit: PermitId, pane: u64, script: &str) -> Result<SessionId, OpenError> {
        self.open_as(permit, pane, self.spec(script), core(&self.sessions)).await
    }

    async fn open_as(&self, permit: PermitId, pane: u64, spec: SpawnSpec, screens: Arc<dyn Screens>) -> Result<SessionId, OpenError> {
        let owner = LaunchOwner::Pane { pane: PaneId(pane) };
        super::open(
            &self.sessions,
            &self.lifecycle(),
            permit,
            owner,
            spec,
            |_| true,
            super::Output::screens(screens),
        )
        .await
    }

    /// Open a session and wait until it has printed `READY` — the point past
    /// which a trap it set is in place.
    pub(crate) async fn open_ready(&self, permit: PermitId, pane: u64, script: &str) -> SessionId {
        use base64::Engine as _;
        let (tell, heard) = std::sync::mpsc::channel::<String>();
        let on_event = move |event| {
            if let SessionEvent::Output { data } = event {
                let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap_or_default();
                let _ = tell.send(String::from_utf8_lossy(&bytes).into_owned());
            }
            true
        };
        let owner = LaunchOwner::Pane { pane: PaneId(pane) };
        let (lifecycle, spec) = (self.lifecycle(), self.spec(script));
        let opened = super::open(
            &self.sessions,
            &lifecycle,
            permit,
            owner,
            spec,
            on_event,
            super::Output::screens(core(&self.sessions)),
        );
        let session = opened.await.expect("started");
        let mut seen = String::new();
        while !seen.contains("READY") {
            seen.push_str(&heard.recv_timeout(Duration::from_secs(5)).expect("READY"));
        }
        session
    }

    /// The lifecycle machine's word on a session: seen, and whether over.
    async fn seen(&self, session: SessionId, ended: bool) {
        for _ in 0..200 {
            let state = self.lifecycle().machine().state().borrow().value.clone();
            if state.sessions.get(&session).is_some_and(|row| row.ended() == ended) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the lifecycle machine never saw {session:?} with ended={ended}");
    }
}

/// However the sessions' watcher ends, the lifecycle machine hears that the
/// sessions are gone, rather than go on admitting launches it would never
/// hear of. Here the sessions machine it watches ends under it.
#[tokio::test(flavor = "multi_thread")]
async fn a_watcher_that_ends_tells_the_lifecycle_the_sessions_are_gone() {
    let journal = tempfile::tempdir().unwrap();
    // The lifecycle's doors stop another machine's sessions: the watched one
    // can end alone.
    let doors = AppDoors::new(SessionMachine::start(STOP_GRACE), crate::worktree::RepoLocks::default(), Arc::new(NoStores));
    let lifecycle = Lifecycle::start(Arc::new(doors), claimed(journal.path()));
    let watched = SessionMachine::start(STOP_GRACE);
    link(&watched, lifecycle.requester(), |_, _| {}, |_| {});
    drop(watched);
    for _ in 0..200 {
        if lifecycle.requester().machine().state().borrow().value.sessions_down {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the lifecycle machine never heard that the sessions are gone");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_launch_with_its_permit_runs_and_its_stop_answers_once_it_is_over() {
    let rig = rig().await;
    let permit = rig.permit(1).await;
    let session = rig.open(permit, 1, "sleep 30").await.expect("started");
    rig.seen(session, false).await;
    assert_eq!(rig.sessions.stop_and_wait(session).await, Stopped::Exited);
    rig.seen(session, true).await;
    let after = rig.sessions.write(session, b"x", Writer::Page);
    assert_eq!(
        after,
        Err(NotDriven::Refused {
            refusal: Refused::NotLive
        }),
        "no input after the end"
    );
}

/// The pane's next process starts once the lifecycle has heard the end of the
/// one before. Whoever is told of that end is told ahead of it, or would take
/// it for the end of the next.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_pane_s_end_is_told_before_the_lifecycle_hears_of_it() {
    let (tell, told) = std::sync::mpsc::channel();
    let pane_over = |lifecycle: Requester| {
        move |pane: PaneId, seen: bool| {
            // Time enough for a lifecycle that was told first.
            std::thread::sleep(Duration::from_millis(100));
            let knows = lifecycle.machine().state().borrow().value.sessions.had_exit(pane);
            tell.send((pane, seen, knows)).unwrap();
        }
    };
    let rig = rig_told(pane_over).await;
    let permit = rig.permit(1).await;
    let session = rig.open(permit, 1, "sleep 30").await.expect("started");
    assert_eq!(rig.sessions.stop_and_wait(session).await, Stopped::Exited);
    rig.seen(session, true).await;
    assert_eq!(told.try_iter().collect::<Vec<_>>(), [(PaneId(1), true, false)]);
}

/// The server may still write for the first of its panes that closes.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_pane_s_end_is_not_told_as_seen_while_its_shared_server_goes_on() {
    let (tell, told) = std::sync::mpsc::channel();
    let rig = rig_told(|_| move |pane, seen| tell.send((pane, seen)).unwrap()).await;
    let client = || SpawnSpec {
        service: Some(SharedService {
            client_config: None,
            client_arg_index: Some(2),
            channel_env: None,
            handoff: None,
            client_endpoint: None,
            plugin: "example".into(),
            inherit_env: None,
            key: "v1".into(),
            command: "/bin/sh".into(),
            args: vec!["-c".into(), r#"echo '{"url":"http://127.0.0.1:1234"}'; read line"#.into()],
            env: Vec::new(),
            ready: Readiness::JsonLine { field: "url".into(), password_env: "CLIENT_PASSWORD".into(), probe: None },
            client_flag: "client".into(),
        }),
        secret: Some("made-up".into()),
        mode: SessionMode::Pane,
        ..rig.spec("sleep 30")
    };
    let mut panes = Vec::new();
    for pane in [1, 2] {
        let permit = rig.permit(pane).await;
        panes.push(rig.open_as(permit, pane, client(), Arc::new(AnyScreen)).await.expect("started"));
    }
    for session in panes {
        assert_eq!(rig.sessions.stop_and_wait(session).await, Stopped::Exited);
        rig.seen(session, true).await;
    }
    assert_eq!(told.try_iter().collect::<Vec<_>>(), [(PaneId(1), false), (PaneId(2), true)]);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_process_deaf_to_term_is_forced_after_the_grace() {
    let grace = Duration::from_millis(100);
    let rig = rig_stopping_after(grace).await;
    let permit = rig.permit(1).await;
    let session = rig.open_ready(permit, 1, "trap '' TERM; echo READY; sleep 30").await;
    let asked = std::time::Instant::now();
    let stopped = tokio::time::timeout(Duration::from_secs(20), rig.sessions.stop_and_wait(session)).await;
    assert_eq!(stopped, Ok(Stopped::Forced));
    assert!(asked.elapsed() >= grace, "made to stop before its grace was over");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn no_permit_no_process_and_one_permit_one_process() {
    let rig = rig().await;
    assert_eq!(rig.open(PermitId(999), 1, "sleep 30").await, Err(OpenError::Refused(Refusal::NotFound)), "forged");
    let permit = rig.permit(1).await;
    let first = rig.open(permit, 1, "sleep 30").await;
    let second = rig.open(permit, 1, "sleep 30").await;
    assert!(first.is_ok());
    assert_eq!(second, Err(OpenError::Refused(Refusal::NotFound)), "spent");
    assert_eq!(rig.sessions.stop_and_wait(first.unwrap()).await, Stopped::Exited);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_launch_cancelled_at_the_boundary_never_starts() {
    let rig = rig().await;
    let permit = rig.permit(2).await;
    // A Close took the attempt over before the door crossed: the attempt the
    // admission will make is the next one; cancel it ahead.
    let attempt = keepdeck_lifecycle::domain::ids::AttemptId(rig.lifecycle().machine().state().borrow().value.next.attempt.next().0);
    assert!(rig.sessions.boundary.cancel(&[attempt]).is_empty());
    let opened = rig.open(permit, 2, "sleep 30").await;
    assert_eq!(opened, Err(OpenError::NotStarted(NotStarted::Cancelled)));
    let mut states = rig.lifecycle().machine().state();
    let heard = tokio::time::timeout(Duration::from_secs(5), states.wait_for(|at| at.value.attempts.is_empty())).await;
    assert!(matches!(heard, Ok(Ok(_))), "the lifecycle machine heard it did not start");
}

/// A pane's request over a service whose server leaves the file `asked`, its
/// client connected by the test adapter: it applies `applied`.
#[cfg(unix)]
fn served(rig: &Rig, applied: Option<&ModelChoice>) -> SpawnSpec {
    let config = serde_json::to_string(&applied).unwrap();
    SpawnSpec {
        service: Some(SharedService {
            client_config: Some(config),
            client_arg_index: None,
            channel_env: None,
            handoff: None,
            client_endpoint: None,
            plugin: testing::PLUGIN.into(),
            inherit_env: None,
            key: "v1".into(),
            command: "/bin/sh".into(),
            args: vec!["-c".into(), r#"echo > "$ROOT/asked"; echo '{"url":"http://127.0.0.1:1234"}'; read line"#.into()],
            env: vec![("ROOT".into(), rig.cwd.clone())],
            ready: Readiness::JsonLine { field: "url".into(), password_env: "CLIENT_PASSWORD".into(), probe: None },
            client_flag: "client".into(),
        }),
        secret: Some("made-up".into()),
        mode: SessionMode::Pane,
        ..rig.spec("sleep 30")
    }
}

/// Opening `spec` for pane 1 is refused for `fault`: no process, no attempt.
#[cfg(unix)]
async fn refused_for(rig: &Rig, spec: SpawnSpec, fault: ChoiceFault) {
    let permit = rig.permit(1).await;
    let refused = rig.open_as(permit, 1, spec, Arc::new(AnyScreen)).await.expect_err("it would not run on the model");
    assert_eq!(refused, OpenError::NotStarted(NotStarted::ChoiceNotCarried(fault)));
    assert_eq!(refused.to_string(), "model-choice-not-carried");
    assert!(rig.sessions.machine.state().borrow().value.rows.is_empty(), "a process was started");
    let mut states = rig.lifecycle().machine().state();
    // The answer borrows the state: kept, it would hold the machine up.
    let heard = tokio::time::timeout(Duration::from_secs(5), states.wait_for(|at| at.value.attempts.is_empty())).await.map(|at| at.is_ok());
    assert_eq!(heard, Ok(true), "the lifecycle machine heard it did not start");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_model_the_plan_does_not_carry_starts_nothing_and_leaves_no_attempt() {
    let rig = rig().await;
    let asked = ModelChoice { id: "asked".into(), effort: None };
    let unsaid = SpawnSpec { model_choice: Some(asked.clone()), ..served(&rig, Some(&asked)) };
    refused_for(&rig, unsaid, ChoiceFault::Missing).await;
    assert!(!std::path::Path::new(&rig.cwd).join("asked").exists(), "the service was asked first");

    let permit = rig.permit(1).await;
    let model_delivery = Some(ModelDelivery { choice: asked.clone(), via: Via::Process });
    let carried = SpawnSpec { model_choice: Some(asked), model_delivery, ..rig.spec("sleep 30") };
    let session = rig.open_as(permit, 1, carried, core(&rig.sessions)).await.expect("its plan carries it");
    assert_eq!(rig.sessions.stop_and_wait(session).await, Stopped::Exited);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_promised_model_opens_the_terminal_only_once_the_adapter_applied_it() {
    let rig = rig().await;
    let asked = ModelChoice { id: "asked".into(), effort: Some("high".into()) };
    let other = ModelChoice { effort: Some("low".into()), ..asked.clone() };
    let over = |via, spec| SpawnSpec {
        model_choice: Some(asked.clone()),
        model_delivery: Some(ModelDelivery { choice: asked.clone(), via }),
        ..spec
    };
    let let_go = std::path::Path::new(&rig.cwd).join(testing::LET_GO);

    refused_for(&rig, over(Via::Native, rig.spec("sleep 30")), ChoiceFault::Missing).await;
    assert!(!let_go.exists(), "no client could apply it");
    for (via, applied, fault) in [
        (Via::Native, None, ChoiceFault::Missing),
        (Via::Native, Some(&other), ChoiceFault::Different),
        (Via::Process, Some(&asked), ChoiceFault::Unasked),
    ] {
        refused_for(&rig, over(via, served(&rig, applied)), fault).await;
        std::fs::remove_file(&let_go).expect("its client was let go");
    }
    refused_for(&rig, served(&rig, Some(&asked)), ChoiceFault::Unasked).await;
    std::fs::remove_file(&let_go).expect("its client was let go");

    let permit = rig.permit(1).await;
    let kept = over(Via::Native, served(&rig, Some(&asked)));
    let session = rig.open_as(permit, 1, kept, Arc::new(AnyScreen)).await.expect("the adapter applied it");
    rig.sessions.stop_and_wait(session).await;
}

/// The close is the reason, whatever the adapter made of the model.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_launch_cancelled_while_its_model_is_applied_reads_as_cancelled() {
    let rig = rig().await;
    let folder = std::path::Path::new(&rig.cwd);
    let asked = ModelChoice { id: "asked".into(), effort: None };
    let spec = SpawnSpec {
        model_choice: Some(asked.clone()),
        model_delivery: Some(ModelDelivery { choice: asked, via: Via::Native }),
        ..served(&rig, None)
    };
    std::fs::write(folder.join(testing::HOLD), "").unwrap();
    let permit = rig.permit(1).await;
    let opened = async {
        tokio::join!(rig.open_as(permit, 1, spec, Arc::new(AnyScreen)), async {
            while !folder.join(testing::CONNECTING).exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let attempt = *rig.lifecycle().machine().state().borrow().value.attempts.keys().next().expect("admitted");
            rig.sessions.boundary.cancel(&[attempt]);
            std::fs::remove_file(folder.join(testing::HOLD)).unwrap();
        })
    };
    let (opened, ()) = tokio::time::timeout(Duration::from_secs(5), opened).await.expect("the launch answers");
    assert_eq!(opened, Err(OpenError::NotStarted(NotStarted::Cancelled)));
}

/// A helper can own the folder before the terminal exists: a Close is told
/// to wait for it, and hears once it is gone.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_launch_cancelled_while_its_client_is_prepared_is_waited_for() {
    let rig = rig().await;
    let root = std::path::Path::new(&rig.cwd);
    let spec = SpawnSpec {
        service: Some(SharedService {
            client_config: Some("{}".into()),
            client_arg_index: None,
            channel_env: None,
            handoff: None,
            client_endpoint: None,
            plugin: "keepdeck.codex".into(),
            inherit_env: None,
            key: "v1".into(),
            command: "/bin/sh".into(),
            args: vec!["-c".into(), r#"cd "$FIXTURE_ROOT" || exit 1; echo > waiting; read line; echo > stopped"#.into()],
            env: vec![("FIXTURE_ROOT".into(), rig.cwd.clone())],
            ready: Readiness::JsonLine { field: "url".into(), password_env: "CLIENT_PASSWORD".into(), probe: None },
            client_flag: "client".into(),
        }),
        secret: Some("made-up".into()),
        mode: SessionMode::Pane,
        ..rig.spec("sleep 30")
    };
    let written = |name: &'static str| async move {
        let wait = async {
            while !root.join(name).exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), wait).await.expect(name);
    };
    let permit = rig.permit(1).await;
    let cancelled = async {
        tokio::join!(rig.open_as(permit, 1, spec, Arc::new(AnyScreen)), async {
            written("waiting").await;
            let attempt = *rig.lifecycle().machine().state().borrow().value.attempts.keys().next().expect("admitted");
            assert_eq!(rig.sessions.boundary.cancel(&[attempt]), [attempt]);
        })
    };
    // Well before the service's own limit, whose failure reads the same.
    let (opened, ()) = tokio::time::timeout(Duration::from_secs(5), cancelled).await.expect("the cancel ends the wait");
    assert_eq!(opened, Err(OpenError::NotStarted(NotStarted::Cancelled)));
    written("stopped").await;
    let mut states = rig.lifecycle().machine().state();
    let heard = tokio::time::timeout(Duration::from_secs(5), states.wait_for(|at| at.value.attempts.is_empty())).await;
    assert!(matches!(heard, Ok(Ok(_))), "the lifecycle machine heard it did not start");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_timed_out_during_admission_reports_not_started() {
    let rig = rig().await;
    let permit = rig.permit(1).await;
    let answer = super::launch(
        &rig.sessions,
        &rig.lifecycle(),
        (permit, LaunchOwner::Pane { pane: PaneId(1) }),
        rig.spec("exit 0"),
        |_| true,
        super::Output::screens(core(&rig.sessions)),
        std::future::ready(()),
    ).await;
    assert_eq!(answer, Err(OpenError::NotStarted(NotStarted::Cancelled)));
    let mut states = rig.lifecycle().machine().state();
    let closed = states.wait_for(|at| at.value.attempts.is_empty() && !at.value.permits.contains_key(&permit));
    assert!(matches!(tokio::time::timeout(Duration::from_secs(5), closed).await, Ok(Ok(_))));
    assert!(rig.sessions.machine.state().borrow().value.rows.is_empty());
    rig.permit(1).await;
}

/// Hold delivery after the wait, so the stop bound can fire before the
/// session reports its child status. The next launch already has a permit.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_unconfirmed_stop_holds_admission_until_the_late_result() {
    let (tell, told) = std::sync::mpsc::channel();
    let rig = rig_told(|_| move |pane, seen| tell.send((pane, seen)).unwrap()).await;
    let first = rig.permit(1).await;
    let next = rig.permit(1).await;
    let (release, wait) = std::sync::mpsc::channel();
    let (at_exit, arrived) = std::sync::mpsc::channel();
    let session = super::open(
        &rig.sessions,
        &rig.lifecycle(),
        first,
        LaunchOwner::Pane { pane: PaneId(1) },
        rig.spec("exit 0"),
        move |event| {
            if matches!(event, SessionEvent::Exit { .. }) {
                at_exit.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            true
        },
        super::Output::screens(core(&rig.sessions)),
    ).await.unwrap();
    arrived.recv_timeout(Duration::from_secs(5)).unwrap();
    rig.seen(session, false).await;
    let id = session.0;
    for event in [SessionEventIn::Stop { id }, SessionEventIn::Grace { id }, SessionEventIn::Bound { id }] {
        rig.sessions.machine.send(event);
    }
    assert_eq!(rig.sessions.stop_and_wait(session).await, Stopped::Unconfirmed);
    assert_eq!(told.recv_timeout(Duration::from_secs(5)).unwrap(), (PaneId(1), false));
    assert_eq!(rig.open(next, 1, "exit 0").await, Err(OpenError::Refused(Refusal::Busy)));
    assert!(!rig.lifecycle().machine().state().borrow().value.sessions[&session].ended());
    release.send(()).unwrap();
    rig.seen(session, true).await;
    assert_eq!(rig.sessions.stop_and_wait(session).await, Stopped::Exited);
    assert!(told.try_recv().is_err(), "usage was already closed");
    let retry = rig.open(rig.permit(1).await, 1, "exit 0").await.unwrap();
    rig.seen(retry, true).await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn dropping_a_queued_open_answer_retires_just_that_session() {
    let rig = rig().await;
    let first = rig.open(rig.permit(1).await, 1, "sleep 30").await.unwrap();
    let other = rig.open(rig.permit(2).await, 2, "sleep 30").await.unwrap();
    let (send, receive) = tokio::sync::oneshot::channel();
    assert!(send.send(super::Handoff { sessions: rig.sessions.clone(), session: Some(first), screens: None }).is_ok());
    drop(receive);
    rig.seen(first, true).await;
    assert!(rig.sessions.machine.state().borrow().value.rows[&other.0].live());
    rig.sessions.stop_and_wait(other).await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn dropping_open_after_spawn_still_registers_and_stops_the_child() {
    use keepdeck_pty_sessions::domain::screens::NoScreen;
    use std::sync::{mpsc, Mutex};

    struct Gate(mpsc::Sender<SessionId>, Mutex<mpsc::Receiver<()>>);
    impl Screens for Gate {
        fn open(&self, id: SessionId, _: u16, _: u16) -> Result<(), NoScreen> {
            self.0.send(id).unwrap();
            self.1.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
            Ok(())
        }
        fn output(&self, _: SessionId, _: Vec<u8>) {}
        fn exited(&self, _: SessionId) {}
    }

    let rig = rig().await;
    let (tell, entered) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let permit = rig.permit(1).await;
    let sessions = rig.sessions.clone();
    let lifecycle = rig.lifecycle();
    let spec = SpawnSpec { mode: SessionMode::Pane, ..rig.spec("sleep 30") };
    let opening = tokio::spawn(async move {
        super::open(
            &sessions, &lifecycle, permit, LaunchOwner::Pane { pane: PaneId(1) }, spec,
            |_| true, super::Output::screens(Arc::new(Gate(tell, Mutex::new(wait)))),
        ).await
    });
    let session = entered.recv_timeout(Duration::from_secs(5)).unwrap();
    opening.abort();
    assert!(opening.await.unwrap_err().is_cancelled());
    release.send(()).unwrap();
    rig.seen(session, true).await;
    assert!(rig.sessions.table.get(session).is_none());
    assert!(rig.lifecycle().machine().state().borrow().value.attempts.is_empty());
}

#[test]
fn the_library_releases_both_identities_before_exit_is_delivered() {
    let pool = crate::mcp::connections::Connections::new("host");
    let attach = || pool.attach("terminal", "/", vec![]);
    let mut deliver = super::with_library(Some(attach().unwrap()), |_| {
        let _replacement = attach().unwrap();
        true
    });
    assert!(attach().is_err());
    assert!(deliver(SessionEvent::Exit { success: true, code: Some(0) }));
}

#[test]
fn failed_admission_or_delivery_releases_the_library() {
    let pool = crate::mcp::connections::Connections::new("host");
    let attach = || pool.attach("terminal", "/", vec![]).unwrap();
    // A refused launch drops its delivery callback without emitting Exit.
    drop(super::with_library(Some(attach()), |_| true));
    let mut deliver = super::with_library(Some(attach()), |_| false);
    assert!(!deliver(SessionEvent::Output { data: String::new() }));
    let _replacement = attach();
}
