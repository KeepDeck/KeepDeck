//! The sessions machine's doors with real processes: the spawn door's
//! sessions, where each mode's output goes and the secrets they hold, who a
//! caller speaks for and the waits for an early one, and the spawn line.

use super::*;
use crate::domain::screens::NoScreen;
use crate::domain::sessions::{Event as SessionsEvent, STOP_GRACE};
use crate::infrastructure::test_support::{first_pid, pid_after, sleeper};
use base64::Engine as _;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Whose session a row is, in these tests: the pane it was opened for.
type Tag = &'static str;

/// What reached a screen, in order.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Opened(SessionId, u16, u16),
    Output(Vec<u8>),
    Exited(SessionId),
}

/// A screen for every Pane session, keeping what reaches it.
#[derive(Default)]
struct Recorder(Mutex<Vec<Seen>>);

impl Screens for Recorder {
    fn open(&self, session: SessionId, cols: u16, rows: u16) -> Result<(), NoScreen> {
        self.0
            .lock()
            .unwrap()
            .push(Seen::Opened(session, cols, rows));
        Ok(())
    }
    fn output(&self, _session: SessionId, bytes: Vec<u8>) {
        self.0.lock().unwrap().push(Seen::Output(bytes));
    }
    fn exited(&self, session: SessionId) {
        self.0.lock().unwrap().push(Seen::Exited(session));
    }
}

/// No screen for anyone; it notes the pid of the process it was asked for.
struct Refusing {
    sessions: SessionMachine<Tag>,
    pid: Mutex<Option<u32>>,
}

impl Screens for Refusing {
    fn open(&self, session: SessionId, _cols: u16, _rows: u16) -> Result<(), NoScreen> {
        *self.pid.lock().unwrap() = self.sessions.table.get(session).and_then(|s| s.pid());
        Err(NoScreen)
    }
    fn output(&self, _session: SessionId, _bytes: Vec<u8>) {
        unreachable!("a refused session has no output to give")
    }
    fn exited(&self, _session: SessionId) {
        unreachable!("a refused session has no end to tell")
    }
}

/// `/bin/sh -c script` at 100×30 in `mode`.
fn spec(script: &str, mode: SessionMode) -> SpawnSpec {
    SpawnSpec {
        service: None,
        command: Some("/bin/sh".into()),
        args: vec!["-c".into(), script.into()],
        env: Vec::new(),
        env_defaults: Vec::new(),
        cwd: None,
        cols: 100,
        rows: 30,
        secret: None,
        mode,
        model_choice: None,
        model_delivery: None,
    }
}

/// A page that hears every event, decoded.
fn page() -> (
    impl FnMut(SessionEvent) -> bool + Send + 'static,
    Receiver<SessionEvent>,
) {
    let (tell, heard) = channel();
    (move |event| tell.send(event).is_ok(), heard)
}

/// What the page heard until the session's exit, the exit last.
fn until_exit(heard: &Receiver<SessionEvent>) -> Vec<SessionEvent> {
    let mut events = Vec::new();
    loop {
        let event = heard
            .recv_timeout(Duration::from_secs(5))
            .expect("the exit");
        let exit = matches!(event, SessionEvent::Exit { .. });
        events.push(event);
        if exit {
            return events;
        }
    }
}

/// A Pane session's screen opens at the spec's size before any output, sees
/// all of it in order and then the end; the page hears only the exit.
#[tokio::test(flavor = "multi_thread")]
async fn a_pane_sessions_output_goes_to_its_screen_and_the_page_hears_only_the_exit() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let screen = Arc::new(Recorder::default());
    let (page, heard) = page();
    let pane = spec("echo one; echo two; exit 3", SessionMode::Pane);
    let opened = sessions
        .open(AttemptId(1), "pane", None, pane, page, screen.clone())
        .await;
    let id = opened.expect("started");

    let events = until_exit(&heard);
    assert_eq!(
        events,
        [SessionEvent::Exit {
            success: false,
            code: Some(3)
        }]
    );
    let seen = std::mem::take(&mut *screen.0.lock().unwrap());
    assert_eq!(
        seen.first(),
        Some(&Seen::Opened(id, 100, 30)),
        "opened first: {seen:?}"
    );
    assert_eq!(
        seen.last(),
        Some(&Seen::Exited(id)),
        "the end last: {seen:?}"
    );
    let output: Vec<u8> = seen[1..seen.len() - 1]
        .iter()
        .flat_map(|seen| match seen {
            Seen::Output(bytes) => bytes.clone(),
            other => panic!("only output between: {other:?}"),
        })
        .collect();
    assert_eq!(output, b"one\r\ntwo\r\n");
}

/// A Pane session with no screen to open is not started: its process is
/// stopped and reaped, and the machine never hears of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_pane_session_with_no_screen_is_not_started_and_its_process_is_gone() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let refusing = Arc::new(Refusing {
        sessions: sessions.clone(),
        pid: Mutex::new(None),
    });
    let (page, heard) = page();
    let pane = spec("echo never; sleep 30", SessionMode::Pane);
    let opened = sessions
        .open(
            AttemptId(1),
            "pane",
            Some(PaneId(1)),
            pane,
            page,
            refusing.clone(),
        )
        .await;

    assert_eq!(opened, Err(NotStarted::NoScreen));
    let pid = refusing
        .pid
        .lock()
        .unwrap()
        .expect("the process the screen was asked for");
    // SAFETY: signal 0 only asks whether the process this test started exists.
    let alive = unsafe { libc::kill(pid as i32, 0) } == 0;
    assert!(!alive, "the process is gone");
    assert!(
        sessions.machine.state().borrow().value.rows.is_empty(),
        "nothing registered"
    );
    assert!(
        sessions.table.locate(pid) == CallerPlace::Outside,
        "nothing in the table"
    );
    assert!(
        heard.recv_timeout(Duration::from_millis(100)).is_err(),
        "the page hears nothing"
    );
}

/// A Bytes session's output goes to the page, then its exit; no screen is
/// asked for anything.
#[tokio::test(flavor = "multi_thread")]
async fn a_bytes_sessions_output_goes_to_the_page_then_its_exit() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let screen = Arc::new(Recorder::default());
    let (page, heard) = page();
    let bytes = spec("echo one; exit 0", SessionMode::Bytes);
    sessions
        .open(AttemptId(1), "pane", None, bytes, page, screen.clone())
        .await
        .expect("started");

    let events = until_exit(&heard);
    let (exit, output) = events.split_last().expect("events");
    assert_eq!(
        exit,
        &SessionEvent::Exit {
            success: true,
            code: Some(0)
        }
    );
    let output: Vec<u8> = output
        .iter()
        .flat_map(|event| match event {
            SessionEvent::Output { data } => base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap(),
            SessionEvent::Exit { .. } => unreachable!("the exit is last"),
        })
        .collect();
    assert_eq!(output, b"one\r\n");
    assert!(screen.0.lock().unwrap().is_empty(), "no screen is asked");
}

/// Waits, up to five seconds, until session `id`'s row is over.
async fn over(sessions: &SessionMachine<Tag>, id: SessionId) {
    let mut states = sessions.machine.state();
    let over = states.wait_for(|at| at.value.rows.get(&id.0).is_some_and(|row| row.over()));
    let within = tokio::time::timeout(Duration::from_secs(5), over).await;
    assert!(matches!(within, Ok(Ok(_))), "session {} never ended", id.0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_reader_is_reconciled_against_the_child_in_the_table() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let (handle, output) = PtySession::spawn(PtySpec {
        args: vec!["15".into()],
        ..PtySpec::command("/bin/sleep", TermSize::default())
    }).unwrap();
    let id = sessions.table.insert(handle, Some(PaneId(1))).ok().unwrap();
    sessions.machine.send(Event::Registered {
        id: id.0, tag: "pane", secret: None, mode: SessionMode::Pane,
    });
    drop(output);
    assert!(!sessions.table.get(id).unwrap().has_exited());
    let owner = sessions.clone();
    let child = sessions.table.get(id).unwrap();
    let wait = tokio::task::spawn_blocking(move || owner.confirm_exit(id, &child));
    over(&sessions, id).await;
    assert_eq!(sessions.stop_and_wait(id).await, Stopped::Unconfirmed);
    let status = tokio::time::timeout(Duration::from_secs(5), wait).await.unwrap().unwrap().unwrap();
    assert!(!status.success);
    assert!(sessions.table.get(id).unwrap().has_exited());
    sessions.table.remove(id);
    sessions.machine.send(Event::Exited { id: id.0, served_on: false });
    let mut states = sessions.machine.state();
    let late = states.wait_for(|at| at.value.rows[&id.0].exit_confirmed());
    assert!(matches!(tokio::time::timeout(Duration::from_secs(5), late).await, Ok(Ok(_))));
    assert_eq!(sessions.stop_and_wait(id).await, Stopped::Exited);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_lost_on_the_exit_itself_does_not_lose_the_wait_result() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let id = sessions.open(
        AttemptId(1), "pane", None, spec("exit 7", SessionMode::Bytes),
        |event| !matches!(event, SessionEvent::Exit { .. }), Arc::new(Recorder::default()),
    ).await.unwrap();
    over(&sessions, id).await;
    assert!(sessions.machine.state().borrow().value.rows[&id.0].exit_confirmed());
    assert!(sessions.table.get(id).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_draining_the_table_does_not_hide_a_confirmed_exit() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let (page, heard) = page();
    let id = sessions.open(
        AttemptId(1), "pane", None, spec("sleep 30", SessionMode::Bytes),
        page, Arc::new(Recorder::default()),
    ).await.unwrap();
    sessions.shutdown();
    assert!(sessions.table.get(id).is_none());
    until_exit(&heard);
    over(&sessions, id).await;
    assert!(sessions.machine.state().borrow().value.rows[&id.0].exit_confirmed());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unpublished_child_needs_a_wait_result_even_after_a_worker_failure() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let id = sessions.table.reserve();
    let (session, output) = PtySession::spawn(PtySpec {
        args: vec!["15".into()],
        ..PtySpec::command("/bin/sleep", TermSize::default())
    }).unwrap();
    let child = Arc::new(session);
    assert!(sessions.table.track(id, &child, None));
    drop(output);
    for reason in [NotStarted::Cancelled, NotStarted::NoScreen, NotStarted::Failed("shutdown".into())] {
        assert_eq!(sessions.after_wait(id, false, reason), NotStarted::Unconfirmed(id));
        assert!(sessions.table.get(id).is_some());
    }
    assert_eq!(sessions.worker_failed(id, None).await, NotStarted::Unconfirmed(id));
    assert!(matches!(sessions.worker_failed(id, Some(child.clone())).await, NotStarted::Failed(_)));
    assert!(child.has_exited());
    assert!(sessions.table.get(id).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_refused_during_shutdown_is_reaped_before_reporting_a_failed_start() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    sessions.shutdown();
    let (page, heard) = page();
    let result = sessions.open(
        AttemptId(1), "pane", None, spec("sleep 30", SessionMode::Bytes),
        page, Arc::new(Recorder::default()),
    ).await;
    assert!(matches!(result, Err(NotStarted::Failed(_))));
    assert!(sessions.machine.state().borrow().value.rows.is_empty());
    assert!(heard.try_recv().is_err());
}

/// A Bytes session whose page is gone is stopped: nobody else hears it.
#[tokio::test(flavor = "multi_thread")]
async fn a_bytes_session_whose_page_is_gone_is_stopped() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let gone = |_event| false;
    let bytes = spec("echo one; sleep 30", SessionMode::Bytes);
    let id = sessions
        .open(
            AttemptId(1),
            "pane",
            None,
            bytes,
            gone,
            Arc::new(Recorder::default()),
        )
        .await
        .expect("started");
    over(&sessions, id).await;
}

/// A Bytes session's program never waits on its page: with the page stuck on
/// its first message, a program writing twice the queue's cap still
/// finishes, and the page, once it moves again, is told what was dropped.
#[tokio::test(flavor = "multi_thread")]
async fn a_bytes_sessions_program_finishes_while_its_page_is_stuck() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let (open_gate, gate) = channel::<()>();
    let (tell, heard) = channel();
    let mut gate = Some(gate);
    let stuck = move |event| {
        if let Some(gate) = gate.take() {
            let _ = gate.recv();
        }
        tell.send(event).is_ok()
    };
    let flood = format!("head -c {} /dev/zero | tr '\\0' 'x'", 2 * OUTPUT_CAP_BYTES);
    let bytes = spec(&flood, SessionMode::Bytes);
    let id = sessions
        .open(
            AttemptId(1),
            "pane",
            None,
            bytes,
            stuck,
            Arc::new(Recorder::default()),
        )
        .await
        .expect("started");

    let deadline = Instant::now() + Duration::from_secs(30);
    let finished = || {
        sessions
            .table
            .get(id)
            .is_some_and(|session| session.has_exited())
    };
    while !finished() {
        assert!(Instant::now() < deadline, "the program waits on its page");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    open_gate.send(()).unwrap();
    let output: Vec<u8> = until_exit(&heard)
        .iter()
        .flat_map(|event| match event {
            SessionEvent::Output { data } => base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap(),
            SessionEvent::Exit { .. } => Vec::new(),
        })
        .collect();
    let marker = b"[keepdeck] dropped ";
    assert!(
        output.windows(marker.len()).any(|at| at == marker),
        "the page is told of the gap"
    );
}

/// A screen that answers its program's first bytes at once through the
/// door, as the terminal core does, and tells whether the door took it.
struct Answering {
    sessions: SessionMachine<Tag>,
    told: Mutex<Option<Sender<Result<(), NotDriven>>>>,
}

impl Screens for Answering {
    fn open(&self, _session: SessionId, _cols: u16, _rows: u16) -> Result<(), NoScreen> {
        Ok(())
    }
    fn output(&self, session: SessionId, _bytes: Vec<u8>) {
        if let Some(tell) = self.told.lock().unwrap().take() {
            let _ = tell.send(self.sessions.write(session, b"\x1b[?1;2c", Writer::Core));
        }
    }
    fn exited(&self, _session: SessionId) {}
}

/// A program asks at once, and its screen answers the first bytes it reads:
/// the door takes the answer. On one thread that never yields while the
/// answer is awaited, so a session whose row the machine has not published
/// yet would be refused.
#[tokio::test]
async fn a_pane_sessions_screen_answers_its_programs_first_bytes() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let (tell, told) = channel();
    let screen = Arc::new(Answering {
        sessions: sessions.clone(),
        told: Mutex::new(Some(tell)),
    });
    let (page, _heard) = page();
    let pane = spec(r"printf '\033[c'; sleep 30", SessionMode::Pane);
    let id = sessions
        .open(AttemptId(1), "pane", None, pane, page, screen)
        .await
        .expect("started");

    let answered = told
        .recv_timeout(Duration::from_secs(5))
        .expect("the screen read the program's first bytes");
    assert_eq!(answered, Ok(()));
    assert_eq!(sessions.stop_and_wait(id).await, Stopped::Exited);
}

/// A session takes its writer's input and size as soon as its id is out:
/// the page's first resize comes right after the spawn's answer.
#[tokio::test]
async fn a_session_takes_its_writer_as_soon_as_its_id_is_out() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let (page, _heard) = page();
    let bytes = spec("sleep 30", SessionMode::Bytes);
    let id = sessions
        .open(
            AttemptId(1),
            "pane",
            None,
            bytes,
            page,
            Arc::new(Recorder::default()),
        )
        .await
        .expect("started");

    assert_eq!(sessions.resize(id, 120, 40, Writer::Page), Ok(()));
    assert_eq!(sessions.write(id, b"x", Writer::Page), Ok(()));
    assert_eq!(sessions.stop_and_wait(id).await, Stopped::Exited);
}

/// A screen whose output panics; it keeps the rest of what reaches it.
#[derive(Default)]
struct Panicking(Recorder);

impl Screens for Panicking {
    fn open(&self, session: SessionId, cols: u16, rows: u16) -> Result<(), NoScreen> {
        self.0.open(session, cols, rows)
    }
    fn output(&self, _session: SessionId, _bytes: Vec<u8>) {
        panic!("a screen that falls on its first output");
    }
    fn exited(&self, session: SessionId) {
        self.0.exited(session)
    }
}

/// A panic in a Pane session's delivery leaves no session behind: once its
/// program ends, its row is over, its screen hears the end and its page the
/// exit.
#[tokio::test(flavor = "multi_thread")]
async fn a_panic_in_a_sessions_delivery_still_ends_the_session() {
    let sessions = SessionMachine::<Tag>::start(STOP_GRACE);
    let screen = Arc::new(Panicking::default());
    let (page, heard) = page();
    let pane = spec("echo one; sleep 1; exit 4", SessionMode::Pane);
    let id = sessions
        .open(AttemptId(1), "pane", None, pane, page, screen.clone())
        .await
        .expect("started");

    over(&sessions, id).await;
    assert_eq!(
        until_exit(&heard),
        [SessionEvent::Exit {
            success: false,
            code: Some(4)
        }]
    );
    let seen = std::mem::take(&mut *screen.0 .0.lock().unwrap());
    assert_eq!(seen, [Seen::Opened(id, 100, 30), Seen::Exited(id)]);
    assert!(sessions.table.get(id).is_none(), "out of the table");
}

/// Pane `pane`'s process running `script`, opened through the spawn door as
/// an attempt of its own with `secret`; and the pid of each `NAME=<pid>` in
/// `names` it prints, waited for.
async fn open_printing(
    sessions: &SessionMachine<Tag>,
    pane: u64,
    script: &str,
    names: &[&str],
    secret: &str,
) -> (SessionId, Vec<u32>) {
    let (tell, heard) = std::sync::mpsc::channel::<String>();
    let on_event = move |event| {
        if let SessionEvent::Output { data } = event {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap_or_default();
            let _ = tell.send(String::from_utf8_lossy(&bytes).into_owned());
        }
        true
    };
    let spec = SpawnSpec {
        service: None,
        command: Some("/bin/sh".into()),
        args: vec!["-c".into(), script.into()],
        env: Vec::new(),
        env_defaults: Vec::new(),
        cwd: None,
        cols: 80,
        rows: 24,
        secret: Some(secret.into()),
        mode: SessionMode::Bytes,
        model_choice: None,
        model_delivery: None,
    };
    let session = sessions
        .open(
            AttemptId(pane),
            "pane",
            Some(PaneId(pane)),
            spec,
            on_event,
            Arc::new(Recorder::default()),
        )
        .await
        .expect("started");
    let mut seen = String::new();
    loop {
        if let Some(pids) = names.iter().map(|name| pid_after(&seen, name)).collect() {
            return (session, pids);
        }
        seen.push_str(
            &heard
                .recv_timeout(Duration::from_secs(5))
                .expect("the pids"),
        );
    }
}

/// A caller from a pane's live terminal speaks for it, at either door, by the
/// secret its plan handed `pty_open`, naming no process or one of that
/// terminal; and for nobody otherwise: another secret, none, a named process elsewhere, a
/// process in no pane's terminal, or once the pane is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_caller_speaks_for_the_pane_whose_live_terminal_holds_its_secret() {
    use Door::{Bridge, Mcp};
    let sessions = SessionMachine::start(STOP_GRACE);
    let (session, pids) =
        open_printing(&sessions, 1, "echo PID=$$; sleep 30", &["PID"], "s-pane").await;
    let pid = pids[0];
    let caller = |pid: Option<u32>, secret: Option<&'static str>, named: Named<u32>, door: Door| {
        let sessions = sessions.clone();
        async move {
            sessions
                .caller(pid, secret.map(Secret::new).as_ref(), named, door)
                .await
        }
    };

    for door in [Mcp, Bridge] {
        assert_eq!(
            caller(Some(pid), Some("s-pane"), Named::None, door).await,
            Ok((PaneId(1), session)),
            "{door:?}"
        );
    }
    // The process a caller names is located too.
    assert_eq!(
        caller(Some(pid), Some("s-pane"), Named::Process(pid), Bridge).await,
        Ok((PaneId(1), session))
    );
    let elsewhere = Named::Process(std::process::id());
    assert_eq!(
        caller(Some(pid), Some("s-pane"), elsewhere, Bridge).await,
        Err(CallerRefusal::NamedOutside)
    );
    assert_eq!(
        caller(Some(pid), Some("s-pane"), Named::NotAProcess, Bridge).await,
        Err(CallerRefusal::NamedNotAProcess)
    );
    for door in [Mcp, Bridge] {
        assert_eq!(
            caller(Some(pid), Some("another"), Named::None, door).await,
            Err(CallerRefusal::WrongSecret)
        );
        assert_eq!(
            caller(Some(pid), None, Named::None, door).await,
            Err(CallerRefusal::NoSecret)
        );
        let outside = caller(
            Some(std::process::id()),
            Some("s-pane"),
            Named::None,
            door,
        )
        .await;
        assert_eq!(
            outside,
            Err(CallerRefusal::OutsideTerminal),
            "this test runs in no pane"
        );
        let unnamed = caller(None, Some("s-pane"), Named::None, door).await;
        assert_eq!(
            unnamed,
            Err(CallerRefusal::OutsideTerminal),
            "a peer the kernel could not name"
        );
    }

    assert_eq!(sessions.stop_and_wait(session).await, Stopped::Exited);
    for door in [Mcp, Bridge] {
        let closed = caller(Some(pid), Some("s-pane"), Named::None, door).await;
        assert_eq!(
            closed,
            Err(CallerRefusal::OutsideTerminal),
            "a closed pane's secret"
        );
    }
}

/// An empty secret handed to a spawn is none, so a caller
/// naming the empty string speaks for nobody. Decided here alone — the page
/// hands its plan's secret over as it holds it.
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_secret_handed_to_a_spawn_opens_no_door() {
    use Door::{Bridge, Mcp};
    let sessions = SessionMachine::start(STOP_GRACE);
    let (session, pids) =
        open_printing(&sessions, 1, "echo PID=$$; sleep 30", &["PID"], "").await;
    for door in [Mcp, Bridge] {
        let caller = sessions
            .caller(Some(pids[0]), Some(&Secret::new("")), Named::None, door)
            .await;
        assert_eq!(caller, Err(CallerRefusal::WrongSecret), "{door:?}");
    }
    assert_eq!(sessions.stop_and_wait(session).await, Stopped::Exited);
}

/// An agent runs its hooks detached, behind a shell that leads a session of
/// its own, and a hook names its agent's group: the bridge takes its word
/// from one session out, the MCP door does not. A daemon's worker stands
/// where a hook does, and names itself: refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_reports_from_one_session_out_and_a_process_naming_itself_there_is_refused() {
    use Door::{Bridge, Mcp};
    let sessions = SessionMachine::start(STOP_GRACE);
    let script = "echo AGENT=$$; \
        perl -e 'use POSIX; setsid(); print \"LEADER=$$\\n\"; \
          if (fork()) { sleep 30; exit } print \"HOOK=$$\\n\"; sleep 30' & wait";
    let (session, pids) =
        open_printing(&sessions, 1, script, &["AGENT", "LEADER", "HOOK"], "s-pane").await;
    let (agent, leader, hook) = (pids[0], pids[1], pids[2]);
    let caller = |named: Named<u32>, door: Door| {
        let sessions = sessions.clone();
        async move {
            sessions
                .caller(Some(hook), Some(&Secret::new("s-pane")), named, door)
                .await
        }
    };

    assert_eq!(caller(Named::Process(agent), Bridge).await, Ok((PaneId(1), session)));
    assert_eq!(
        caller(Named::None, Bridge).await,
        Ok((PaneId(1), session)),
        "as one naming no process is today"
    );
    assert_eq!(
        caller(Named::Process(hook), Bridge).await,
        Err(CallerRefusal::NamedOutside)
    );
    assert_eq!(
        caller(Named::None, Mcp).await,
        Err(CallerRefusal::OutsideTerminal)
    );

    for pid in [hook, leader] {
        // SAFETY: processes this test started; they left the terminal's
        // group, so its stop would not reach them.
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }
    assert_eq!(sessions.stop_and_wait(session).await, Stopped::Exited);
}

/// The MCP door's word on `pid` naming `secret`, for the tests of the wait.
async fn mcp_caller(
    sessions: &SessionMachine<Tag>,
    pid: u32,
    secret: Option<&str>,
) -> Result<PaneId, CallerRefusal> {
    sessions
        .caller(
            Some(pid),
            secret.map(Secret::new).as_ref(),
            Named::None,
            Door::Mcp,
        )
        .await
        .map(|(pane, _)| pane)
}

/// The spawn door puts a process in the table before the machine hears of
/// it. A caller that early is waited for and admitted once the row lands. On
/// the real machine runtime, so a borrow of its state held across the wait
/// would stop the very row arriving: this test then hangs (checked).
#[tokio::test(start_paused = true)]
async fn a_caller_early_in_its_terminal_is_admitted_once_the_session_is_registered() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (terminal, events) = sleeper("echo PID=$$; sleep 30");
    let pid = first_pid(&events);
    let id = sessions
        .table
        .insert(terminal, Some(PaneId(1)))
        .ok()
        .unwrap();
    let late = sessions.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        late.machine.send(SessionsEvent::Registered {
            id: id.0,
            tag: "pane-1",
            secret: Some(Secret::new("s")),
            mode: SessionMode::Bytes,
        });
    });

    assert_eq!(mcp_caller(&sessions, pid, Some("s")).await, Ok(PaneId(1)));
    sessions.table.shutdown(Duration::from_millis(200));
}

/// A terminal the machine never registers is refused once the wait is spent,
/// and not before.
#[tokio::test(start_paused = true)]
async fn a_terminal_never_registered_is_refused_once_the_wait_is_spent() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (terminal, events) = sleeper("echo PID=$$; sleep 30");
    let pid = first_pid(&events);
    sessions
        .table
        .insert(terminal, Some(PaneId(1)))
        .ok()
        .unwrap();

    let asked = tokio::time::Instant::now();
    assert_eq!(
        mcp_caller(&sessions, pid, Some("s")).await,
        Err(CallerRefusal::NeverRegistered)
    );
    assert!(
        asked.elapsed() >= CALLER_WAIT,
        "refused after {:?}",
        asked.elapsed()
    );
    // No secret is refused at once, unregistered terminal or not.
    let asked = tokio::time::Instant::now();
    assert_eq!(
        mcp_caller(&sessions, pid, None).await,
        Err(CallerRefusal::NoSecret)
    );
    assert_eq!(asked.elapsed(), Duration::ZERO);
    sessions.table.shutdown(Duration::from_millis(200));
}

/// A process runs from the OS spawn on, before the spawn door hands it to the
/// table. A caller that early is asked about again once the spawn is over,
/// and admitted once its row lands.
#[tokio::test(start_paused = true)]
async fn a_caller_whose_terminal_is_not_in_the_table_yet_is_admitted_once_it_is() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (terminal, events) = sleeper("echo PID=$$; sleep 30");
    let pid = first_pid(&events);
    let (begun, spawning) = tokio::sync::oneshot::channel();
    let door = sessions.clone();
    tokio::spawn(async move {
        let opening = door.table.opening();
        begun.send(()).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let id = door.table.insert(terminal, Some(PaneId(1))).ok().unwrap();
        drop(opening);
        door.machine.send(SessionsEvent::Registered {
            id: id.0,
            tag: "pane-1",
            secret: Some(Secret::new("s")),
            mode: SessionMode::Bytes,
        });
    });
    spawning.await.unwrap();

    assert_eq!(mcp_caller(&sessions, pid, Some("s")).await, Ok(PaneId(1)));
    sessions.table.shutdown(Duration::from_millis(200));
}

/// A terminal that ends while its row is awaited is not judged by what the
/// table said before the wait: the row lands live, the terminal is gone, and
/// the caller is refused.
#[tokio::test(start_paused = true)]
async fn a_terminal_that_ends_while_its_row_is_awaited_is_refused() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (terminal, events) = sleeper("echo PID=$$; sleep 30");
    let pid = first_pid(&events);
    let id = sessions
        .table
        .insert(terminal, Some(PaneId(1)))
        .ok()
        .unwrap();
    let handle = sessions.table.get(id).unwrap();
    let late = sessions.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        // The exit is seen by the table first; the machine hears of the
        // registration before it hears of the exit.
        late.table.remove(id);
        late.machine.send(SessionsEvent::Registered {
            id: id.0,
            tag: "pane-1",
            secret: Some(Secret::new("s")),
            mode: SessionMode::Bytes,
        });
    });

    assert_eq!(
        mcp_caller(&sessions, pid, Some("s")).await,
        Err(CallerRefusal::OutsideTerminal)
    );
    handle.force_stop();
}

/// The spawn line hides a pane's secret wherever it stands, inside a JSON
/// argument too, and prints no environment value.
#[test]
fn the_spawn_line_carries_no_secret_and_no_env_value() {
    let secret = Secret::new("9a1e-pane");
    let line = spawn_line(
        "opencode",
        &[
            "--config".into(),
            r#"{"deck":{"path":"/s","client":"9a1e-pane"}}"#.into(),
        ],
        &[("KEEPDECK_BRIDGE".into(), r#"{"token":"9a1e-pane"}"#.into())],
        Some("/repo"),
        Some(&secret),
    );
    assert!(!line.contains(secret.expose()), "{line}");
    assert!(
        line.contains("KEEPDECK_BRIDGE") && line.contains("<secret>") && line.contains("--config"),
        "{line}"
    );

    // Outside the arguments as well: in the command, and in the folder.
    let line = spawn_line(
        "/bin/9a1e-pane",
        &[],
        &[],
        Some("/tmp/9a1e-pane/repo"),
        Some(&secret),
    );
    assert!(!line.contains(secret.expose()), "{line}");
    assert!(
        line.contains("cmd=/bin/<secret>") && line.contains("/tmp/<secret>/repo"),
        "{line}"
    );
}

/// Whether nothing of a session that is over is still to be written.
fn has_written_all(machine: &SessionMachine<Tag>, id: SessionId) -> bool {
    let row = machine.machine.state().borrow().value.rows[&id.0].clone();
    assert!(row.over());
    row.has_written_all()
}

fn shared_spec(dir: &std::path::Path) -> SpawnSpec {
    use crate::domain::wire::{Readiness, SharedService};
    let mut launch = spec("", SessionMode::Pane);
    launch.cwd = Some(dir.to_str().unwrap().into());
    launch.args.clear();
    launch
        .env_defaults
        .push(("KEEPDECK_FIXTURE".into(), "never".into()));
    launch.secret = Some("fixture-secret".into());
    launch
        .env
        .push(("KEEPDECK_CLIENT_FIXTURE".into(), "ok".into()));
    launch.service = Some(SharedService {
        client_config: None,
        client_arg_index: None,
        channel_env: None,
        handoff: None,
        client_endpoint: None,
        plugin: "example".into(),
        inherit_env: None,
        key: "v1".into(),
        command: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            r#"
          echo started >> starts
          echo '{"url":"http://127.0.0.1:1234"}'
          read line
          echo stopped >> stops
        "#
            .into(),
        ],
        env: vec![("FIXTURE_ROOT".into(), dir.to_str().unwrap().into())],
        ready: Readiness::JsonLine {
            field: "url".into(),
            password_env: "CLIENT_PASSWORD".into(),
            probe: None,
        },
        // /bin/sh <script> <endpoint>
        client_flag: "client.sh".into(),
    });
    launch
}

async fn connect(
    machine: &SessionMachine<Tag>,
    pane: u64,
    mut launch: SpawnSpec,
) -> Result<SessionId, NotStarted> {
    let service = launch.service.as_mut().unwrap();
    service.args[1].insert_str(0, "cd \"$FIXTURE_ROOT\" || exit 1; ");
    machine.boundary.claim(AttemptId(pane))?;
    machine
        .open(
            AttemptId(pane),
            "client",
            Some(PaneId(pane)),
            launch,
            |_| true,
            Arc::new(Recorder::default()),
        )
        .await
}

async fn wait_for_lines(path: &std::path::Path, n: usize) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .count()
            < n
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("fixture did not reach expected state");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_background_reader_and_a_terminal_hold_the_same_generation() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("client.sh"),
        "echo ready >> clients; exec sleep 30",
    )
    .unwrap();
    let mut reader = shared_spec(root).service.unwrap();
    reader.args[1].insert_str(0, "cd \"$FIXTURE_ROOT\" || exit 1; ");
    reader.client_flag.clear();
    reader.client_arg_index = Some(2);
    let (rpc, pane) = tokio::join!(
        machine.acquire_service(&reader, None),
        connect(&machine, 1, shared_spec(root))
    );
    let rpc = rpc.unwrap();
    wait_for_lines(&root.join("clients"), 1).await;
    machine.stop_and_wait(pane.unwrap()).await;
    assert!(!root.join("stops").exists());
    assert_eq!(rpc.address().unwrap(), "http://127.0.0.1:1234");
    reader.key = "other".into();
    assert!(machine.acquire_service(&reader, None).await.is_err());
    rpc.release().await;
    wait_for_lines(&root.join("stops"), 1).await;
    assert_eq!(
        std::fs::read_to_string(root.join("starts")).unwrap(),
        "started\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_is_given_the_endpoint_its_adapter_puts_before_the_server() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("client.sh"),
        "echo \"$1\" >> clients; exec sleep 30",
    )
    .unwrap();
    let direct = connect(&machine, 1, shared_spec(root)).await.unwrap();
    let mut fronted = shared_spec(root);
    fronted.service.as_mut().unwrap().client_endpoint = Some("unix:///adapter/front".into());
    let front = connect(&machine, 2, fronted).await.unwrap();
    wait_for_lines(&root.join("clients"), 2).await;
    let mut given: Vec<String> = std::fs::read_to_string(root.join("clients"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    given.sort();
    assert_eq!(given, ["http://127.0.0.1:1234", "unix:///adapter/front"]);
    machine.stop_and_wait(direct).await;
    machine.stop_and_wait(front).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finished_helper_can_hand_the_process_to_a_later_terminal() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("helper.sh"), "echo helper >> clients").unwrap();
    std::fs::write(
        root.join("client.sh"),
        "echo pane >> clients; exec sleep 30",
    )
    .unwrap();
    let mut helper = shared_spec(root);
    helper.mode = SessionMode::Bytes;
    helper.secret = None;
    let service = helper.service.as_mut().unwrap();
    service.args[1].insert_str(0, "cd \"$FIXTURE_ROOT\" || exit 1; ");
    service.client_flag = "helper.sh".into();
    service.handoff = Some("operation".into());
    let (emit, heard) = page();
    machine
        .open(
            AttemptId(1),
            "helper",
            None,
            helper,
            emit,
            Arc::new(Recorder::default()),
        )
        .await
        .unwrap();
    wait_for_lines(&root.join("clients"), 1).await;
    tokio::task::spawn_blocking(move || until_exit(&heard))
        .await
        .unwrap();
    assert!(!root.join("stops").exists());
    let mut target = shared_spec(root);
    target.service.as_mut().unwrap().handoff = Some("operation".into());
    let pane = connect(&machine, 2, target).await.unwrap();
    wait_for_lines(&root.join("clients"), 2).await;
    machine.stop_and_wait(pane).await;
    wait_for_lines(&root.join("stops"), 1).await;
    assert_eq!(
        std::fs::read_to_string(root.join("starts")).unwrap(),
        "started\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn preparations_end_independently_on_rollback_and_page_loss() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("client.sh"), "echo pane >> clients").unwrap();
    for (index, key) in ["a", "b"].into_iter().enumerate() {
        machine
            .service_preparation("example".into(), key.into(), true)
            .await
            .unwrap();
        let mut target = shared_spec(root);
        target.service.as_mut().unwrap().handoff = Some(key.into());
        let pane = connect(&machine, index as u64 + 1, target).await.unwrap();
        wait_for_lines(&root.join("clients"), index + 1).await;
        machine.stop_and_wait(pane).await;
    }
    for (plugin, key) in [("example", "a"), ("example", "a"), ("other", "b")] {
        machine
            .service_preparation(plugin.into(), key.into(), false)
            .await
            .unwrap();
    }
    assert!(!root.join("stops").exists());
    machine.page_gone();
    wait_for_lines(&root.join("stops"), 1).await;
    assert_eq!(
        std::fs::read_to_string(root.join("starts")).unwrap(),
        "started\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_clients_start_once_and_only_the_last_exit_stops_their_service() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("client.sh"),
        r#"
        test "$1" = http://127.0.0.1:1234 && test -n "$CLIENT_PASSWORD" && test -z "$KEEPDECK_FIXTURE" && test "$KEEPDECK_CLIENT_FIXTURE" = ok || exit 1
        echo ready >> clients
        exec sleep 30
    "#,
    )
    .unwrap();
    let nested = root.join("other project");
    std::fs::create_dir(&nested).unwrap();
    std::fs::copy(root.join("client.sh"), nested.join("client.sh")).unwrap();
    let mut second = shared_spec(root);
    second.cwd = Some(nested.to_str().unwrap().into());
    let (a, b) = tokio::join!(
        connect(&machine, 1, shared_spec(root)),
        connect(&machine, 2, second)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    wait_for_lines(&root.join("clients"), 1).await;
    wait_for_lines(&nested.join("clients"), 1).await;
    assert_eq!(
        std::fs::read_to_string(root.join("starts")).unwrap(),
        "started\n"
    );
    machine.stop_and_wait(a).await;
    assert!(!root.join("stops").exists());
    assert!(!has_written_all(&machine, a), "the server goes on, and may write for it");
    assert!(machine.table.get(b).is_some());
    let mut other = shared_spec(root);
    other.service.as_mut().unwrap().key = "different-profile".into();
    assert!(matches!(
        connect(&machine, 4, other).await,
        Err(NotStarted::Failed(_))
    ));
    let mut other = shared_spec(root);
    other.service.as_mut().unwrap().plugin = "another-agent".into();
    let c = connect(&machine, 3, other).await.unwrap();
    wait_for_lines(&root.join("clients"), 2).await;
    assert_eq!(
        std::fs::read_to_string(root.join("starts")).unwrap(),
        "started\nstarted\n"
    );
    machine.stop_and_wait(b).await;
    assert!(has_written_all(&machine, b), "its server went first");
    wait_for_lines(&root.join("stops"), 1).await;
    machine.stop_and_wait(c).await;
    assert!(has_written_all(&machine, c), "the only one of its server");
    wait_for_lines(&root.join("stops"), 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_clients_keep_secrets_private_and_cancellation_releases_the_start() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut launch = shared_spec(root);
    launch
        .service
        .as_mut()
        .unwrap()
        .args
        .push("fixture-secret".into());
    assert!(matches!(
        connect(&machine, 1, launch).await,
        Err(NotStarted::Failed(_))
    ));
    machine.boundary.cancel(&[AttemptId(2)]);
    assert_eq!(
        connect(&machine, 2, shared_spec(root)).await,
        Err(NotStarted::Cancelled)
    );
    assert!(!root.join("starts").exists());
    let mut waiting = shared_spec(root);
    waiting.service.as_mut().unwrap().args[1] =
        "echo waiting > waiting; read line; echo stopped >> stops".into();
    let (result, ()) = tokio::join!(connect(&machine, 3, waiting), async {
        wait_for_lines(&root.join("waiting"), 1).await;
        assert_eq!(machine.boundary.cancel(&[AttemptId(3)]), [AttemptId(3)]);
    });
    assert_eq!(result, Err(NotStarted::Cancelled));
    wait_for_lines(&root.join("stops"), 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_interrupts_readiness_and_prevents_relaunch() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut launch = shared_spec(root);
    launch.service.as_mut().unwrap().args[1] =
        "echo waiting > waiting; read line; echo stopped >> stops".into();
    let (result, ()) = tokio::join!(connect(&machine, 1, launch), async {
        wait_for_lines(&root.join("waiting"), 1).await;
        let start = Instant::now();
        machine.table.shutdown(Duration::from_millis(250));
        assert!(start.elapsed() < Duration::from_secs(3));
    });
    assert!(matches!(result, Err(NotStarted::Failed(_))));
    wait_for_lines(&root.join("stops"), 1).await;
    assert!(connect(&machine, 2, shared_spec(root)).await.is_err());
    assert!(!root.join("starts").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_client_cannot_release_a_replacement_service() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("client.sh"),
        r#"
          trap 'echo lost >> lost; while [ ! -f release ]; do sleep 0.02; done; exit' TERM
          echo live >> clients
          while true; do sleep 0.05; done
        "#,
    )
    .unwrap();
    let recipe = || {
        let mut launch = shared_spec(root);
        launch.service.as_mut().unwrap().args[1] = r#"
          if [ -f starts ]; then
              echo starting >> replacement
              while [ ! -f proceed ]; do sleep 0.02; done
          fi
          echo $$ >> starts
          echo '{"url":"http://127.0.0.1:1234"}'
          read line
          echo stopped >> stops
        "#
        .into();
        launch
    };
    let a = connect(&machine, 1, recipe()).await.unwrap();
    wait_for_lines(&root.join("clients"), 1).await;
    let pid: i32 = std::fs::read_to_string(root.join("starts"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // Only the fixture the test just started.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    // No further attach should be needed to detect a crash.
    wait_for_lines(&root.join("lost"), 1).await;
    let (b, ()) = tokio::join!(connect(&machine, 2, recipe()), async {
        wait_for_lines(&root.join("replacement"), 1).await;
        // The replacement is blocked. The old exit must still publish.
        std::fs::write(root.join("release"), "").unwrap();
        let mut states = machine.machine.state();
        drop(
            tokio::time::timeout(
                Duration::from_secs(2),
                states.wait_for(|at| at.value.rows[&a.0].over()),
            )
            .await
            .unwrap()
            .unwrap(),
        );
        assert!(machine.table.get(a).is_none());
        assert!(!has_written_all(&machine, a), "in doubt: a server runs");
        std::fs::write(root.join("proceed"), "").unwrap();
    });
    let b = b.unwrap();
    wait_for_lines(&root.join("starts"), 2).await;
    machine.stop_and_wait(a).await;
    assert!(!root.join("stops").exists());
    machine.stop_and_wait(b).await;
    wait_for_lines(&root.join("stops"), 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_whose_server_died_has_written_all() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("client.sh"), "echo live >> clients; exec sleep 30").unwrap();
    let mut launch = shared_spec(root);
    launch.service.as_mut().unwrap().args[1] = r#"
          echo '{"url":"http://127.0.0.1:1234"}'
          while [ ! -f die ]; do sleep 0.02; done
        "#
    .into();
    let id = connect(&machine, 1, launch).await.unwrap();
    wait_for_lines(&root.join("clients"), 1).await;
    std::fs::write(root.join("die"), "").unwrap();
    let mut states = machine.machine.state();
    let over = states.wait_for(|at| at.value.rows[&id.0].over());
    drop(tokio::time::timeout(Duration::from_secs(10), over).await.unwrap().unwrap());
    assert!(has_written_all(&machine, id));
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_the_page_cancels_the_handshake_but_allows_the_next_page() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let previous = machine.for_current_page();
    let mut launch = shared_spec(root);
    launch.service.as_mut().unwrap().args[1] =
        "echo waiting > waiting; read line; sleep 0.1; echo stopped >> stops".into();
    let (result, ()) = tokio::join!(connect(&machine, 1, launch), async {
        wait_for_lines(&root.join("waiting"), 1).await;
        machine.page_gone();
    });
    assert_eq!(result, Err(NotStarted::Cancelled));
    assert_eq!(
        connect(&previous, 3, shared_spec(root)).await,
        Err(NotStarted::Cancelled)
    );
    assert!(!root.join("starts").exists());
    assert!(
        root.join("stops").exists(),
        "helper still owns the directory"
    );
    std::fs::write(root.join("client.sh"), "exec sleep 30").unwrap();
    let id = connect(&machine, 2, shared_spec(root)).await.unwrap();
    machine.stop_and_wait(id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_the_starter_preserves_the_pending_handshake_for_the_other_client() {
    let machine = SessionMachine::<Tag>::start(STOP_GRACE);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("client.sh"), "exec sleep 30").unwrap();
    let mut launch = shared_spec(root);
    launch.service.as_mut().unwrap().args[1] = r#"
        echo start >> starts
        while [ ! -f proceed ]; do sleep 0.02; done
        echo '{"url":"http://127.0.0.1:1234"}'
        read line
    "#
    .into();
    let first = launch;
    let mut second = shared_spec(root);
    second.service.clone_from(&first.service);
    let (a, b, ()) = tokio::join!(
        connect(&machine, 1, first),
        async {
            wait_for_lines(&root.join("starts"), 1).await;
            connect(&machine, 2, second).await
        },
        async {
            machine.table.services.wait_for_waiters(2).await;
            assert_eq!(machine.boundary.cancel(&[AttemptId(1)]), [AttemptId(1)]);
            machine.table.services.wait_for_waiters(1).await;
            std::fs::write(root.join("proceed"), "").unwrap();
        }
    );
    assert_eq!(a, Err(NotStarted::Cancelled));
    assert_eq!(
        std::fs::read_to_string(root.join("starts")).unwrap(),
        "start\n"
    );
    machine.stop_and_wait(b.unwrap()).await;
}
