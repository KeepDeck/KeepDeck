//! The core with the PTY feature's real doors and real programs in Pane
//! sessions: a screen needs the page's claim, a program's title reaches the
//! page that claimed last, a later claim is a new page life, the layout's
//! sizes reach the program, a release answers what it did — and a flood
//! reaches the screen whole and in order.

use super::*;
use crate::session_machine::Tag;
use keepdeck_lifecycle::domain::ids::{AttemptId, PaneId};
use keepdeck_lifecycle::domain::machine::LaunchOwner;
use keepdeck_pty_sessions::domain::mode::SessionMode;
use keepdeck_pty_sessions::domain::wire::{SessionEvent, SpawnSecrets, SpawnSpec};
use keepdeck_pty_sessions::infrastructure::boundary::NotStarted;
use keepdeck_terminal::domain::display::TerminalDisplay;
use keepdeck_terminal::domain::frame::{CellText, Frame};
use keepdeck_terminal::domain::keys::Writer;
use keepdeck_terminal::domain::layout::{Epoch, ViewId};
use keepdeck_terminal::domain::theme::Rgba;
use keepdeck_vt::{LineNo, PromptMark};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Condvar;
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

/// A clipboard that keeps nothing: a test of the core's that writes none,
/// and the spawn door's, whose core no page claims.
pub(crate) struct NoClipboard;

impl Clipboard for NoClipboard {
    fn write(&self, _: String) {}
}

/// A clipboard that keeps every text written to it, in order.
#[derive(Default)]
struct Pasteboard(Mutex<Vec<String>>);

impl Clipboard for Pasteboard {
    fn write(&self, text: String) {
        lock(&self.0).push(text);
    }
}

impl Pasteboard {
    fn texts(&self) -> Vec<String> {
        lock(&self.0).clone()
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

/// The size `session`'s program says next, in a title after the number of
/// its answer.
fn next_size(facts: &Receiver<TerminalFact>, session: SessionId) -> String {
    let title = next_title(facts, session);
    match title.split_once(' ') {
        Some((_, size)) => size.to_string(),
        None => panic!("not a numbered size: {title:?}"),
    }
}

/// A layout of the first epoch that places no hole: the display's, which
/// the core passes over.
fn no_holes() -> Layout {
    Layout {
        epoch: Epoch(1),
        shown: Vec::new(),
        ghost: None,
        blur: 0.0,
    }
}

/// Enter, pressed as the page sends it: an empty «paste and send».
fn enter() -> Input {
    Input::Paste {
        text: String::new(),
        submit: true,
        by: Writer::Person,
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
    let core = TerminalCore::new(sessions.clone(), Arc::new(NoClipboard));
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
    let core = TerminalCore::new(sessions.clone(), Arc::new(NoClipboard));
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

/// A display that counts the page lives it is told of, and shows nothing.
struct Lives(Arc<AtomicUsize>);

impl TerminalDisplay for Lives {
    fn connect(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn place(&self, _: Layout) {}

    fn show(&self, _: ViewId, _: Arc<Frame>) {}

    fn release(&self, _: ViewId) {}
}

#[tokio::test(flavor = "multi_thread")]
async fn every_claim_after_the_first_is_a_new_page_life_for_the_terminals() {
    let sessions = SessionMachine::start();
    let core = TerminalCore::new(sessions, Arc::new(NoClipboard));
    let (facts, _heard) = sink();
    core.claim(theme(), facts).expect("the terminals start");
    let lives = Arc::new(AtomicUsize::new(0));
    core.terminals()
        .expect("claimed")
        .attach(Arc::new(Lives(Arc::clone(&lives))));
    for claim in 1..=2 {
        let (facts, _heard) = sink();
        core.claim(theme(), facts).expect("claimed again");
        assert_eq!(
            lives.load(Ordering::SeqCst),
            claim,
            "each later claim forgets the views of the page before"
        );
    }
}

#[test]
fn a_title_a_fall_and_a_last_word_go_to_the_page_and_no_other_fact() {
    const S: SessionId = SessionId(7);
    let (facts, heard) = sink();
    let out = outlet(Arc::new(Mutex::new(facts)));
    out(S, Out::Fact(Fact::Cwd("file:///tmp".into())));
    out(
        S,
        Out::Fact(Fact::Prompt {
            mark: PromptMark::PromptStart,
            line: LineNo(0),
            col: 0,
        }),
    );
    out(S, Out::Fact(Fact::IconName("icon".into())));
    out(S, Out::Fact(Fact::Clipboard(keepdeck_vt::Clipboard::Query)));
    out(S, Out::Fact(Fact::Title("named".into())));
    out(S, Out::Fell);
    out(S, Out::Freed);
    let heard: Vec<TerminalFact> = heard.try_iter().collect();
    assert_eq!(
        heard,
        [
            title(S, "named"),
            TerminalFact::Fell { session: S },
            TerminalFact::Freed { session: S }
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_layouts_size_reaches_the_terminals_program() {
    let sessions = SessionMachine::start();
    let core = TerminalCore::new(sessions.clone(), Arc::new(NoClipboard));
    let (facts, heard) = sink();
    core.claim(theme(), facts).expect("the terminals start");
    // Each answer numbered: a terminal hands out a title only when it is
    // new.
    let script = r#"n=0; printf '\033]2;ready\007'; while read line; do n=$((n+1)); printf '\033]2;%s %s\007' "$n" "$(stty size)"; done"#;
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    hear(&heard, &title(id, "ready"));
    core.input(id, enter());
    assert_eq!(next_size(&heard, id), "24 80", "the spec's size first");

    core.layout(
        no_holes(),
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
        let size = next_size(&heard, id);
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
    let core = TerminalCore::new(sessions.clone(), Arc::new(NoClipboard));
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

/// The numbers `from` to `to`, a line each.
fn numbers(from: u32, to: u32) -> String {
    let lines: Vec<String> = (from..=to).map(|n| n.to_string()).collect();
    lines.join("\n")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_puts_the_terminals_buffer_on_the_cores_clipboard_and_answers_its_size() {
    let sessions = SessionMachine::start();
    let pasteboard = Arc::new(Pasteboard::default());
    let core = TerminalCore::new(sessions.clone(), Arc::clone(&pasteboard) as _);
    assert_eq!(
        core.copy(SessionId(1)).await,
        Copied::Nothing,
        "no claim, no terminal"
    );
    let (facts, heard) = sink();
    core.claim(theme(), facts).expect("the terminals start");
    let script = r"seq 1 30; printf '\033]2;printed\007'; sleep 30";
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    hear(&heard, &title(id, "printed"));
    let text = numbers(1, 30);
    assert_eq!(
        core.copy(id).await,
        Copied::Text {
            lines: 30,
            bytes: text.len() as u32
        }
    );
    assert_eq!(pasteboard.texts(), [text], "on the core's clipboard");
    assert_eq!(
        core.copy(SessionId(99)).await,
        Copied::Nothing,
        "a session with no terminal"
    );
    sessions.stop_and_wait(id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_limit_the_page_sets_is_what_its_terminals_keep() {
    let sessions = SessionMachine::start();
    let pasteboard = Arc::new(Pasteboard::default());
    let core = TerminalCore::new(sessions.clone(), Arc::clone(&pasteboard) as _);
    let (facts, heard) = sink();
    core.claim(theme(), facts).expect("the terminals start");
    core.set_history_limit(5);
    // 40 lines on a screen of 24 rows, the cursor's below them: 17 went
    // into the history, which keeps the last 5.
    let script = r"seq 1 40; printf '\033]2;printed\007'; sleep 30";
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    hear(&heard, &title(id, "printed"));
    let copied = core.copy(id).await;
    assert_eq!(pasteboard.texts(), [numbers(13, 40)]);
    assert!(matches!(copied, Copied::Text { lines: 28, .. }));
    sessions.stop_and_wait(id).await;
}

/// What a flooded terminal handed out: its latest Frame, and the titles it
/// told the page — each a line's number, the last of the lines its piece
/// of output held — which must only grow.
#[derive(Default)]
struct Seen {
    heard: Mutex<Heard>,
    came: Condvar,
}

#[derive(Clone, Default)]
struct Heard {
    frame: Option<Arc<Frame>>,
    /// The last title heard, as its line's number.
    last: Option<usize>,
    /// The first title not past the one before it, and that one.
    wrong: Option<(String, Option<usize>)>,
}

impl Seen {
    fn frame(&self, frame: Arc<Frame>) {
        lock(&self.heard).frame = Some(frame);
        self.came.notify_all();
    }

    fn fact(&self, fact: TerminalFact) {
        let TerminalFact::Title { title, .. } = fact else {
            return;
        };
        let mut heard = lock(&self.heard);
        if heard.wrong.is_some() {
            return;
        }
        match title.parse::<usize>() {
            Ok(n) if heard.last.is_none_or(|last| n > last) => heard.last = Some(n),
            _ => heard.wrong = Some((title, heard.last)),
        }
        self.came.notify_all();
    }

    /// Waits, up to `within`, until the title of line `last` came and the
    /// latest Frame's text is `tail`; what came by then.
    fn until(&self, last: usize, tail: &str, within: Duration) -> Heard {
        let deadline = Instant::now() + within;
        let mut heard = lock(&self.heard);
        loop {
            let shown = heard.frame.as_deref().map(text).unwrap_or_default();
            let left = deadline.saturating_duration_since(Instant::now());
            let whole = heard.last == Some(last) && shown == tail;
            if whole || heard.wrong.is_some() || left.is_zero() {
                return heard.clone();
            }
            heard = self
                .came
                .wait_timeout(heard, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// A Frame's rows as text, each without its trailing blanks.
fn text(frame: &Frame) -> String {
    let rows: Vec<String> = frame
        .rows
        .iter()
        .map(|row| {
            let cells: String = row
                .cells
                .iter()
                .map(|cell| match &cell.text {
                    CellText::Blank => " ".to_string(),
                    CellText::Char(c) => c.to_string(),
                    CellText::Cluster(cluster) => cluster.to_string(),
                })
                .collect();
            cells.trim_end().to_string()
        })
        .collect();
    rows.join("\n").trim_end().to_string()
}

/// A display that keeps the latest Frame it is shown, in `seen`.
struct Recorder(Arc<Seen>);

impl TerminalDisplay for Recorder {
    fn connect(&self) {}

    fn place(&self, _: Layout) {}

    fn show(&self, _: ViewId, frame: Arc<Frame>) {
        self.0.frame(frame);
    }

    fn release(&self, _: ViewId) {}
}

/// The core as the page's claim builds it, its facts to `seen` — and its
/// terminals shown on a display that keeps their latest Frame there, which
/// the claim attaches none to while the window has none.
fn seen_by(sessions: &SessionMachine, seen: &Arc<Seen>) -> TerminalCore {
    let core = TerminalCore::new(sessions.clone(), Arc::new(NoClipboard));
    let sink = Arc::clone(seen);
    core.claim(theme(), Box::new(move |fact| sink.fact(fact)))
        .expect("the terminals start");
    core.terminals()
        .expect("claimed")
        .attach(Arc::new(Recorder(Arc::clone(seen))));
    core
}

/// `session`'s terminal shown in the page's one view, at the size it
/// opened with.
fn one_view(core: &TerminalCore, session: SessionId) {
    let view = ViewTerminal {
        view: ViewId(1),
        session,
        cols: 80,
        rows: 24,
    };
    core.layout(no_holes(), &[view]);
}

/// Line `n` of the flood's file as the screen shows it: its number, then
/// letters that start where the number says.
fn shown(n: usize) -> String {
    let letters: String = (0..52)
        .map(|i| char::from(b'a' + ((n + i) % 26) as u8))
        .collect();
    format!("{n:010} {letters}")
}

/// How long a line of the flood's file is.
const LINE: usize = 79;

/// Line `n` of the flood's file: the number as its title (OSC 2), which
/// no screen shows but the terminal reports — the last of each piece of
/// output, so the titles heard only grow while the lines come in order —
/// then the line shown.
fn line(n: usize) -> String {
    format!("\x1b]2;{n:010}\x07{}\n", shown(n))
}

/// `cat` of a file of numbered lines of about `bytes` bytes, in a Pane
/// session whose screen is the core's: once the page hears the exit, the
/// titles came in order up to the last line's, and the screen's last Frame
/// shows the file's last 23 lines, byte for byte, the cursor's row below
/// them — each the line of its number, so no line was lost or split on the
/// way. Returns how long the whole file took to reach the screen.
async fn cat_flood(bytes: usize) -> Duration {
    let lines = bytes / LINE;
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("numbered.txt");
    let mut file = String::with_capacity(lines * LINE);
    for n in 0..lines {
        file.push_str(&line(n));
    }
    assert_eq!(file.len(), lines * LINE);
    std::fs::write(&path, &file).expect("the file is written");
    let tail: Vec<String> = (lines - 23..lines).map(shown).collect();
    let tail = tail.join("\n");

    let sessions = SessionMachine::start();
    let seen = Arc::new(Seen::default());
    let core = seen_by(&sessions, &seen);
    let started = Instant::now();
    let (opened, page) = open(&sessions, &core, 1, "/bin/cat", &[&path.to_string_lossy()]).await;
    let id = opened.expect("cat starts");
    one_view(&core, id);
    let within = Duration::from_secs(300);
    assert_eq!(
        exit(&page, within),
        SessionEvent::Exit {
            success: true,
            code: Some(0)
        }
    );
    let Heard { frame, last, wrong } = seen.until(lines - 1, &tail, within);
    let took = started.elapsed();
    assert_eq!(
        wrong, None,
        "a line out of order: (its title, the one before)"
    );
    assert_eq!(last, Some(lines - 1), "the last line read");
    let frame = frame.expect("a Frame");
    assert_eq!(text(&frame), tail, "the screen shows the file's tail");
    let numbers: Vec<u64> = frame.rows.iter().map(|row| row.id.line.0).collect();
    let due: Vec<u64> = (lines - 23..=lines).map(|n| n as u64).collect();
    assert_eq!(numbers, due, "each line its own, none lost or split");
    assert_eq!(core.release(id), Released::Freed);
    took
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cat_flood_reaches_the_screen_whole_and_in_order() {
    cat_flood(8 * 1024 * 1024).await;
}

/// The same with 100 MB: run once, in release, its time recorded in the
/// PTY feature's README (`cargo test -p keepdeck --release cat_100_mb --
/// --ignored --nocapture`).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "100 MB: run by hand, in release"]
async fn cat_100_mb_reaches_the_screen_whole_and_in_order() {
    let took = cat_flood(100 * 1000 * 1000).await;
    eprintln!("cat 100 MB: on the screen, whole, in {took:?}");
}
