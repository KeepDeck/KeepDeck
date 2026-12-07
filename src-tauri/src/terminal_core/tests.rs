//! The core with the PTY feature's real doors and real programs in Pane
//! sessions: a screen needs the page's claim, a program's title reaches the
//! page that claimed last, the layout's sizes reach the program, a release
//! answers what it did.

use super::*;
use crate::session_machine::Tag;
use keepdeck_lifecycle::domain::ids::{AttemptId, PaneId};
use keepdeck_lifecycle::domain::machine::LaunchOwner;
use keepdeck_pty_sessions::domain::mode::SessionMode;
use keepdeck_pty_sessions::domain::wire::{SessionEvent, SpawnSecrets, SpawnSpec};
use keepdeck_pty_sessions::infrastructure::boundary::NotStarted;
use keepdeck_terminal::domain::layout::{Epoch, ViewId};
use keepdeck_terminal::domain::theme::Rgba;
use keepdeck_vt::Clipboard;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// How long something a program is to do may take.
const WAIT: Duration = Duration::from_secs(5);

fn theme() -> TerminalTheme {
    let gray = |v: u8| Rgba {
        r: v,
        g: v,
        b: v,
        a: 255,
    };
    TerminalTheme {
        foreground: gray(220),
        background: gray(20),
        cursor: gray(240),
        cursor_text: gray(0),
        selection: gray(100),
        ansi: std::array::from_fn(|i| gray(10 * i as u8)),
    }
}

/// A facts channel, and what it hears.
fn sink() -> (FactSink, Receiver<TerminalFact>) {
    let (tell, heard) = channel();
    (
        Box::new(move |fact| {
            let _ = tell.send(fact);
        }),
        heard,
    )
}

fn title(session: SessionId, title: &str) -> TerminalFact {
    TerminalFact::Title {
        session,
        title: title.into(),
    }
}

/// Waits for `fact` on `facts`, passing over the others.
fn hear(facts: &Receiver<TerminalFact>, fact: &TerminalFact) {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match facts.recv_timeout(left) {
            Ok(heard) if &heard == fact => return,
            Ok(_) => {}
            Err(_) => panic!("never heard {fact:?}"),
        }
    }
}

/// The next title `session`'s program gives.
fn next_title(facts: &Receiver<TerminalFact>, session: SessionId) -> String {
    match facts.recv_timeout(WAIT) {
        Ok(TerminalFact::Title { session: of, title }) if of == session => title,
        other => panic!("no title came: {other:?}"),
    }
}

/// Enter, pressed as the page sends it: an empty «paste and send».
fn enter() -> Input {
    Input::Paste {
        text: String::new(),
        submit: true,
    }
}

/// `command args` in a Pane session at 80×24, opened through the PTY
/// feature's door with the core as its screens; the page's channel heard.
async fn open(
    sessions: &SessionMachine,
    core: &TerminalCore,
    n: u64,
    command: &str,
    args: &[&str],
) -> (Result<SessionId, NotStarted>, Receiver<SessionEvent>) {
    let spec = SpawnSpec {
        command: Some(command.into()),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        env: Vec::new(),
        env_defaults: Vec::new(),
        cwd: None,
        cols: 80,
        rows: 24,
        secrets: SpawnSecrets::default(),
        mode: SessionMode::Pane,
    };
    let tag = Tag {
        owner: LaunchOwner::Pane { pane: PaneId(n) },
        dir: None,
        attempt: AttemptId(n),
    };
    let (tell, heard) = channel();
    let page = move |event| tell.send(event).is_ok();
    let opened = sessions
        .open(AttemptId(n), tag, None, spec, page, Arc::new(core.clone()))
        .await;
    (opened, heard)
}

/// `script` under `/bin/sh` in a Pane session, opened.
async fn shell(
    sessions: &SessionMachine,
    core: &TerminalCore,
    n: u64,
    script: &str,
) -> (SessionId, Receiver<SessionEvent>) {
    let (opened, page) = open(sessions, core, n, "/bin/sh", &["-c", script]).await;
    (opened.expect("the session starts"), page)
}

/// The exit the page hears, after nothing else.
fn exit(page: &Receiver<SessionEvent>, within: Duration) -> SessionEvent {
    match page.recv_timeout(within) {
        Ok(event @ SessionEvent::Exit { .. }) => event,
        other => panic!("not the exit, alone: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pane_session_before_any_claim_is_not_started() {
    let sessions = SessionMachine::start();
    let core = TerminalCore::new(sessions.clone());
    let (opened, _page) = open(&sessions, &core, 1, "/bin/sh", &["-c", "sleep 30"]).await;
    assert_eq!(opened, Err(NotStarted::NoScreen));
    assert!(
        sessions.machine.state().borrow().value.rows.is_empty(),
        "nothing registered"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_programs_title_reaches_the_page_that_claimed_last() {
    let sessions = SessionMachine::start();
    let core = TerminalCore::new(sessions.clone());
    let (first, first_heard) = sink();
    assert_eq!(
        core.claim(theme(), first).expect("the terminals start"),
        MARKER
    );
    let script = r"printf '\033]2;one\007'; read line; printf '\033]2;two\007'; read line";
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    hear(&first_heard, &title(id, "one"));

    let (second, second_heard) = sink();
    assert_eq!(core.claim(theme(), second).expect("claimed again"), MARKER);
    core.input(id, enter());
    hear(&second_heard, &title(id, "two"));
    assert_eq!(
        first_heard.try_recv().ok(),
        None,
        "the first page hears no more"
    );
    sessions.stop_and_wait(id).await;
}

#[test]
fn a_title_and_a_fall_go_to_the_page_and_no_other_fact() {
    const S: SessionId = SessionId(7);
    let (facts, heard) = sink();
    let out = outlet(Arc::new(Mutex::new(facts)));
    out(S, Out::Fact(Fact::Cwd("file:///tmp".into())));
    out(S, Out::Fact(Fact::IconName("icon".into())));
    out(S, Out::Fact(Fact::Clipboard(Clipboard::Query)));
    out(S, Out::Fact(Fact::Title("named".into())));
    out(S, Out::Fell);
    let heard: Vec<TerminalFact> = heard.try_iter().collect();
    assert_eq!(
        heard,
        [title(S, "named"), TerminalFact::Fell { session: S }]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_layouts_size_reaches_the_terminals_program() {
    let sessions = SessionMachine::start();
    let core = TerminalCore::new(sessions.clone());
    let (facts, heard) = sink();
    core.claim(theme(), facts).expect("the terminals start");
    let script = r#"printf '\033]2;ready\007'; while read line; do printf '\033]2;%s\007' "$(stty size)"; done"#;
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    hear(&heard, &title(id, "ready"));
    core.input(id, enter());
    assert_eq!(next_title(&heard, id), "24 80", "the spec's size first");

    let layout = Layout {
        epoch: Epoch(1),
        shown: Vec::new(),
        ghost: None,
        blur: 0.0,
    };
    core.layout(
        layout,
        &[ViewTerminal {
            view: ViewId(1),
            session: id,
            cols: 100,
            rows: 30,
        }],
    );
    // The program hears a size once the resize has settled: asked until it
    // says so.
    let deadline = Instant::now() + WAIT;
    loop {
        core.input(id, enter());
        let size = next_title(&heard, id);
        if size == "30 100" {
            break;
        }
        assert_eq!(size, "24 80", "the old size until the new one");
        assert!(
            Instant::now() < deadline,
            "the layout's size never reached the program"
        );
    }
    sessions.stop_and_wait(id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_release_frees_a_terminal_its_program_left_and_then_nothing() {
    let sessions = SessionMachine::start();
    let core = TerminalCore::new(sessions.clone());
    assert_eq!(
        core.release(SessionId(1)),
        Released::Nothing,
        "no claim, no terminal"
    );
    let (facts, _heard) = sink();
    core.claim(theme(), facts).expect("the terminals start");
    let (id, page) = shell(&sessions, &core, 1, "printf done; exit 0").await;
    exit(&page, WAIT);
    assert_eq!(core.release(id), Released::Freed, "its exit freed nothing");
    assert_eq!(core.release(id), Released::Nothing);
}
