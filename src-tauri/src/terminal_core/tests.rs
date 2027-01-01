//! The core with the PTY feature's real doors, real programs in Pane
//! sessions, and a window whose display records what it is told: a screen
//! needs the page's claim, the first claim attaches the display, a
//! program's title reaches the page that claimed last, a later claim is a
//! new page life that hears the display as it stands and frees the
//! terminals of the one before, the layout reaches the display and its
//! sizes the program — none while the window's machine says the window is
//! not settled, then the last once — a release answers what it did and a
//! released terminal's last word is the page's last of it — and a flood
//! reaches the screen whole and in order.

use super::recording::{self, RecordingWindow, Told, CELL, SCALE};
use super::*;
use crate::session_machine::Tag;
use keepdeck_lifecycle::domain::ids::{AttemptId, PaneId};
use keepdeck_lifecycle::domain::machine::LaunchOwner;
use keepdeck_pty_sessions::domain::mode::SessionMode;
use keepdeck_pty_sessions::domain::sessions::STOP_GRACE;
use keepdeck_pty_sessions::domain::wire::{SessionEvent, SpawnSpec};
use keepdeck_pty_sessions::infrastructure::boundary::NotStarted;
use keepdeck_terminal::domain::clipboard::Reply;
use keepdeck_terminal::domain::display::{DisplayFact, TerminalDisplay};
use keepdeck_terminal::domain::frame::Frame;
use keepdeck_terminal::domain::gesture::{Phase, ScrollInput};
use keepdeck_terminal::domain::keys::{Entry, Writer};
use keepdeck_terminal::domain::layout::{CssRect, Epoch, Placed, ViewId};
use keepdeck_terminal::domain::links::LinkKind;
use keepdeck_terminal::domain::pointer::{Action, Button, Pointer};
use keepdeck_terminal::domain::search::SearchOptions;
use keepdeck_terminal::domain::theme::Rgba;
use keepdeck_terminal::infrastructure::terminals::{Terminals, Took};
use keepdeck_terminal_api::Grid;
use keepdeck_vt::{LineNo, Mods, PromptMark};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Condvar;
use std::time::{Duration, Instant};

/// How long something a program is to do may take.
const WAIT: Duration = Duration::from_secs(5);
/// How long to listen for what must not come.
pub(crate) const QUIET: Duration = Duration::from_millis(300);

/// The text the tests' pages claim the terminals at.
pub(crate) const TEXT: TextSize = TextSize {
    size: 13.0,
    line_height: 16.0,
};

/// The colours the tests' pages claim the terminals in.
pub(crate) fn theme() -> TerminalTheme {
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
        selection: gray(100),
        found: gray(110),
        found_current: gray(120),
        scrollbar: gray(130),
        ansi: std::array::from_fn(|i| gray(10 * i as u8)),
    }
}

/// A clipboard that keeps nothing and holds nothing: a test of the core's
/// that writes and reads none, and the spawn door's, whose core no page
/// claims.
pub(crate) struct NoClipboard;

impl Clipboard for NoClipboard {
    fn write(&self, _: String) {}

    fn text(&self, reply: Reply) {
        reply(None);
    }

    fn image_file(&self, reply: Reply) {
        reply(None);
    }
}

/// A clipboard that keeps every text written to it, in order, and holds
/// what a test puts on it for a read: a text, an image's file.
#[derive(Default)]
struct Pasteboard {
    written: Mutex<Vec<String>>,
    text: Mutex<Option<String>>,
    image: Mutex<Option<String>>,
}

impl Clipboard for Pasteboard {
    fn write(&self, text: String) {
        lock(&self.written).push(text);
    }

    fn text(&self, reply: Reply) {
        let text = lock(&self.text).clone();
        std::thread::spawn(move || reply(text));
    }

    fn image_file(&self, reply: Reply) {
        let image = lock(&self.image).clone();
        std::thread::spawn(move || reply(image));
    }
}

impl Pasteboard {
    fn texts(&self) -> Vec<String> {
        lock(&self.written).clone()
    }
}

/// What the recording window's display was told, as a test compares it.
#[derive(Debug, PartialEq)]
enum Call {
    Attached(TextSize),
    Connect,
    Place(Layout),
    /// A view's Frame, as text.
    Show(ViewId, String),
    Release(ViewId),
    Forget(ViewId),
}

impl From<&Told> for Call {
    fn from(told: &Told) -> Call {
        match told {
            Told::Attached(text) => Call::Attached(*text),
            Told::Connect => Call::Connect,
            Told::Place(layout) => Call::Place(layout.clone()),
            Told::Show(view, frame) => Call::Show(*view, recording::text(frame)),
            Told::Release(view) => Call::Release(*view),
            Told::Forget(view) => Call::Forget(*view),
        }
    }
}

/// What the display was told and not asked for yet.
fn calls(told: &Receiver<Told>) -> Vec<Call> {
    told.try_iter().map(|told| Call::from(&told)).collect()
}

/// A window whose display records, and which hands on where its display
/// tells what it says of itself — for a test to tell more, as a display
/// does after it attached.
struct Recorded {
    recording: RecordingWindow,
    facts: Sender<WindowFacts>,
}

impl WindowDisplay for Recorded {
    fn attach(
        &self,
        text: TextSize,
        told: WindowFacts,
        terminals: &Arc<Terminals>,
    ) -> Option<Arc<dyn TerminalDisplay>> {
        let _ = self.facts.send(told.clone());
        self.recording.attach(text, told, terminals)
    }
}

/// The core, its window's display recording what it is told — to the
/// channel answered, with the facts its display tells.
fn recorded(sessions: &SessionMachine) -> (TerminalCore, Receiver<Told>, Receiver<WindowFacts>) {
    let (tell, told) = channel();
    let (facts, display) = channel();
    let recording = RecordingWindow::new(move |told| {
        let _ = tell.send(told);
    });
    let window = Recorded { recording, facts };
    let core = TerminalCore::new(
        sessions.clone(),
        Arc::new(NoClipboard),
        Box::new(window),
        Box::new(|_| ()),
    );
    (core, told, display)
}

/// A window whose display does not attach.
struct Unattached;

impl WindowDisplay for Unattached {
    fn attach(
        &self,
        _: TextSize,
        _: WindowFacts,
        _: &Arc<Terminals>,
    ) -> Option<Arc<dyn TerminalDisplay>> {
        None
    }
}

/// What the recording display says of itself at attach, as the page hears
/// it.
fn attached_facts() -> Vec<TerminalFact> {
    vec![
        TerminalFact::Transparency { on: true },
        TerminalFact::Scale { scale: SCALE },
        TerminalFact::CellMetrics { cell: CELL },
        TerminalFact::ScrollerStyle {
            style: ScrollerStyle::Overlay,
            track: 0.0,
        },
    ]
}

/// A facts channel, and what it hears.
pub(crate) fn sink() -> (FactSink, Receiver<TerminalFact>) {
    let (tell, heard) = channel();
    (
        Box::new(move |fact| {
            let _ = tell.send(fact);
        }),
        heard,
    )
}

pub(crate) fn title(session: SessionId, title: &str) -> TerminalFact {
    TerminalFact::Title {
        session,
        title: title.into(),
    }
}

/// Waits for `fact` on `facts`, passing over the others.
pub(crate) fn hear(facts: &Receiver<TerminalFact>, fact: &TerminalFact) {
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

/// The next title `session`'s program gives, past what the person entered.
fn next_title(facts: &Receiver<TerminalFact>, session: SessionId) -> String {
    loop {
        match facts.recv_timeout(WAIT) {
            Ok(TerminalFact::Title { session: of, title }) if of == session => return title,
            Ok(TerminalFact::Entered { session: of, .. }) if of == session => {}
            other => panic!("no title came: {other:?}"),
        }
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

/// A view as a test's page lays it out: the terminal it shows, and the
/// size in cells of its hole on the recording display's cells.
#[derive(Clone, Copy)]
struct Hole {
    terminal: ViewTerminal,
    cols: u16,
    rows: u16,
}

/// View 1 showing `session`'s terminal in a hole of `cols` × `rows` cells,
/// taking input.
fn hole(session: SessionId, cols: u16, rows: u16) -> Hole {
    Hole {
        terminal: ViewTerminal {
            view: ViewId(1),
            session,
            form: None,
            input: true,
        },
        cols,
        rows,
    }
}

/// The page's layout of `views`, each in a hole of its own: its cells of
/// [`CELL`] at [`SCALE`], beside the recording display's overlay
/// scrollbar, which takes no track.
fn holes(views: &[Hole]) -> Layout {
    let points = |px: u32, cells: u16| f64::from(px) / SCALE * f64::from(cells);
    let shown = views
        .iter()
        .map(|each| Placed {
            view: each.terminal.view,
            rect: CssRect {
                x: 0.0,
                y: 0.0,
                width: points(CELL.width, each.cols),
                height: points(CELL.height, each.rows),
            },
            clip: None,
        })
        .collect();
    Layout {
        epoch: Epoch(1),
        shown,
        ghost: None,
        blur: 0.0,
        gone: Vec::new(),
        held: false,
        stage: None,
    }
}

/// `views` laid out as the page lays them out: in their holes.
fn lay(core: &TerminalCore, views: &[Hole]) {
    let terminals: Vec<ViewTerminal> = views.iter().map(|each| each.terminal).collect();
    core.layout(holes(views), &terminals);
}

/// Enter, pressed as the page sends it: an empty «paste and send».
pub(crate) fn enter() -> Input {
    Input::Paste {
        text: String::new(),
        submit: true,
        by: Writer::Person,
    }
}

/// The size a test's session opens at when the test names none.
const OPENED: Grid = Grid { cols: 80, rows: 24 };

/// `command args` in a Pane session of `size`, opened through the PTY
/// feature's door with the core as its screens; the page's channel heard.
async fn open(
    sessions: &SessionMachine,
    core: &TerminalCore,
    n: u64,
    size: Grid,
    command: &str,
    args: &[&str],
) -> (Result<SessionId, NotStarted>, Receiver<SessionEvent>) {
    let spec = SpawnSpec {
        service: None,
        command: Some(command.into()),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        env: Vec::new(),
        env_defaults: Vec::new(),
        cwd: None,
        cols: size.cols,
        rows: size.rows,
        secret: None,
        mode: SessionMode::Pane,
        model_choice: None,
        model_delivery: None,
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

/// `script` under `/bin/sh` in a Pane session at 80×24, opened.
async fn shell(
    sessions: &SessionMachine,
    core: &TerminalCore,
    n: u64,
    script: &str,
) -> (SessionId, Receiver<SessionEvent>) {
    shell_at(sessions, core, n, OPENED, script).await
}

/// `script` under `/bin/sh` in a Pane session of `size`, opened.
pub(crate) async fn shell_at(
    sessions: &SessionMachine,
    core: &TerminalCore,
    n: u64,
    size: Grid,
    script: &str,
) -> (SessionId, Receiver<SessionEvent>) {
    let (opened, page) = open(sessions, core, n, size, "/bin/sh", &["-c", script]).await;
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
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, told, _) = recorded(&sessions);
    let (opened, _page) = open(&sessions, &core, 1, OPENED, "/bin/sh", &["-c", "sleep 30"]).await;
    assert_eq!(opened, Err(NotStarted::NoScreen));
    assert!(
        sessions.machine.state().borrow().value.rows.is_empty(),
        "nothing registered"
    );
    assert_eq!(calls(&told), [], "no display attached");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_claim_attaches_the_display_at_its_text_and_no_later_one_does() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, told, _) = recorded(&sessions);
    let (facts, heard) = sink();
    assert_eq!(core.claim(theme(), TEXT, facts), Ok(MARKER));
    assert_eq!(calls(&told), [Call::Attached(TEXT)]);
    let heard: Vec<TerminalFact> = heard.try_iter().collect();
    assert_eq!(
        heard,
        attached_facts(),
        "what the display said as it attached, on the claim's channel"
    );
    let larger = TextSize {
        size: 20.0,
        line_height: 24.0,
    };
    let (facts, _heard) = sink();
    core.claim(theme(), larger, facts).expect("claimed again");
    assert_eq!(calls(&told), [Call::Connect], "a new page life, no attach");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_later_claim_is_a_new_page_life_that_hears_the_display_as_it_stands() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, told, facts_of) = recorded(&sessions);
    let (facts, first) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    assert_eq!(calls(&told), [Call::Attached(TEXT)]);
    let display = facts_of.try_recv().expect("attached");
    // The window moves to a screen of another scale: the display says so
    // once, to the page that claimed.
    let cell = CellMetrics {
        width: 8,
        height: 16,
    };
    display.display(DisplayFact::Scale(1.0));
    display.display(DisplayFact::CellMetrics(cell));
    display.display(DisplayFact::Occlusion(true));
    let first: Vec<TerminalFact> = first.try_iter().skip(4).collect();
    assert_eq!(
        first,
        [
            TerminalFact::Scale { scale: 1.0 },
            TerminalFact::CellMetrics { cell }
        ],
        "whether the window shows is the display's own"
    );
    for _ in 0..2 {
        let (facts, heard) = sink();
        core.claim(theme(), TEXT, facts).expect("claimed again");
        assert_eq!(calls(&told), [Call::Connect], "the views forgotten");
        let heard: Vec<TerminalFact> = heard.try_iter().collect();
        assert_eq!(
            heard,
            [
                TerminalFact::Transparency { on: true },
                TerminalFact::Scale { scale: 1.0 },
                TerminalFact::CellMetrics { cell },
                TerminalFact::ScrollerStyle {
                    style: ScrollerStyle::Overlay,
                    track: 0.0
                },
            ],
            "the display's facts as they stand, in order"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_display_that_does_not_attach_leaves_the_terminals_running_without_it() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let core = TerminalCore::new(
        sessions.clone(),
        Arc::new(NoClipboard),
        Box::new(Unattached),
        Box::new(|_| ()),
    );
    let (facts, heard) = sink();
    assert_eq!(core.claim(theme(), TEXT, facts), Ok(MARKER));
    assert_eq!(heard.try_recv().ok(), None, "no transparency, no fact");
    let (id, _page) = shell(&sessions, &core, 1, r"printf '\033]2;up\007'; sleep 30").await;
    hear(&heard, &title(id, "up"));
    sessions.stop_and_wait(id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_layout_is_placed_on_the_display_and_a_page_gone_is_a_new_page_life() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, told, _) = recorded(&sessions);
    core.page_gone();
    let (facts, _heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let _attached = calls(&told);
    let view = hole(SessionId(7), 80, 24);
    lay(&core, &[view]);
    assert_eq!(calls(&told), [Call::Place(holes(&[view]))]);
    core.page_gone();
    assert_eq!(calls(&told), [Call::Connect]);
}

/// Waits until `session` is over, as the sessions machine says.
async fn ended(sessions: &SessionMachine, session: SessionId) {
    let mut states = sessions.machine.state();
    let over = states.wait_for(|at| at.value.rows.get(&session.0).is_some_and(|row| row.over()));
    tokio::time::timeout(WAIT, over)
        .await
        .expect("it ends in time")
        .expect("the machine runs");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_claim_and_the_pages_death_stop_the_sessions_and_free_the_terminals_of_the_page_life_before(
) {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, _) = recorded(&sessions);
    let (facts, _heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let (first, _page) = shell(&sessions, &core, 1, "sleep 30").await;
    let (facts, later) = sink();
    core.claim(theme(), TEXT, facts).expect("claimed again");
    // Its terminal is gone at once; its last word reaches the page that
    // claimed, which never knew it.
    assert_eq!(core.release(first), Released::Nothing, "freed already");
    assert_eq!(core.input(first, enter()), Took::NoTerminal);
    hear(&later, &TerminalFact::Freed { session: first });
    ended(&sessions, first).await;

    let (second, _page) = shell(&sessions, &core, 2, "sleep 30").await;
    core.page_gone();
    assert_eq!(core.release(second), Released::Nothing, "freed already");
    assert_eq!(core.input(second, enter()), Took::NoTerminal);
    hear(&later, &TerminalFact::Freed { session: second });
    ended(&sessions, second).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_programs_title_reaches_the_page_that_claimed_last() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, _) = recorded(&sessions);
    let (first, first_heard) = sink();
    assert_eq!(
        core.claim(theme(), TEXT, first)
            .expect("the terminals start"),
        MARKER
    );
    let script = r"printf '\033]2;one\007'; sleep 30";
    let (one, _page) = shell(&sessions, &core, 1, script).await;
    hear(&first_heard, &title(one, "one"));
    hear(&first_heard, &TerminalFact::Launched { session: one });

    let (second, second_heard) = sink();
    assert_eq!(
        core.claim(theme(), TEXT, second).expect("claimed again"),
        MARKER
    );
    let script = r"printf '\033]2;two\007'; sleep 30";
    let (two, _page) = shell(&sessions, &core, 2, script).await;
    hear(&second_heard, &title(two, "two"));
    assert_eq!(
        first_heard.try_recv().ok(),
        None,
        "the first page hears no more"
    );
    sessions.stop_and_wait(two).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn program_status_reaches_the_page_in_order_without_a_visible_view() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, _) = recorded(&sessions);
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts).unwrap();
    let script = r"printf '\033]7501;state=working:app=demo\007\033]7501;state=done:app=demo\033\\'; sleep 30";
    let (session, _page) = shell(&sessions, &core, 1, script).await;
    for state in ["working", "done"] {
        hear(
            &heard,
            &TerminalFact::ProgramStatus {
                session,
                state: state.into(),
                app: Some("demo".into()),
                id: None,
                reason: None,
                progress: None,
            },
        );
    }
    sessions.stop_and_wait(session).await;
}

#[test]
fn a_title_a_fall_and_a_last_word_go_to_the_page_but_private_facts_stay_out() {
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

/// The page counts its views from the first again in each life, so the fact
/// names the session as well.
#[test]
fn a_view_not_taken_where_it_was_sent_is_told_to_the_page_with_its_session() {
    const S: SessionId = SessionId(7);
    let (facts, heard) = sink();
    let out = outlet(Arc::new(Mutex::new(facts)));
    let view = ViewId(3);
    out(S, Out::Unreached { view });
    let heard: Vec<TerminalFact> = heard.try_iter().collect();
    assert_eq!(heard, [TerminalFact::Unreached { session: S, view }]);
}

/// `session`'s terminal shown in the page's one view, at the size it
/// opened with.
fn one_view(core: &TerminalCore, session: SessionId) -> Hole {
    let view = hole(session, 80, 24);
    lay(core, &[view]);
    view
}

/// Waits for `view` to be shown `text`, passing over everything else.
fn shown_in(told: &Receiver<Told>, view: ViewId, text: &str) {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match told.recv_timeout(left).as_ref().map(Call::from) {
            Ok(Call::Show(shown, frame)) if shown == view && frame == text => return,
            Ok(_) => {}
            Err(_) => panic!("{view:?} never showed {text:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_displays_cell_and_scale_reach_the_views_of_the_terminals() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, told, facts_of) = recorded(&sessions);
    let (facts, _heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    assert_eq!(calls(&told), [Call::Attached(TEXT)]);
    let display = facts_of.try_recv().expect("attached");
    let (id, _page) = shell(&sessions, &core, 1, "printf shown; sleep 30").await;
    let view = one_view(&core, id).terminal.view;
    shown_in(&told, view, "shown");
    std::thread::sleep(QUIET);
    let _drawn = calls(&told);
    // The same cell at another scale: the views measure by both, so they
    // draw what they show anew.
    display.display(DisplayFact::Scale(1.0));
    display.display(DisplayFact::CellMetrics(CELL));
    shown_in(&told, view, "shown");
    sessions.stop_and_wait(id).await;
}

/// What the window's display says on macOS reaches the page as the page
/// reads it: transparency off — for any reason — is off, and the page stays
/// opaque; on is on; the display's own facts as they come; what the GPU and
/// the render loop say, and what making panes cost, not at all.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn the_displays_word_reaches_the_page_as_it_reads_it() {
    use keepdeck_terminal::infrastructure::macos::display::{Fact, GpuFact, Opaque, Transparency};
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, facts_of) = recorded(&sessions);
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let display = facts_of.try_recv().expect("attached");
    let _attached: Vec<TerminalFact> = heard.try_iter().collect();
    for fact in [
        Fact::Transparency(Transparency::Off(Opaque::StillOpaque)),
        Fact::Transparency(Transparency::Off(Opaque::NoKey)),
        Fact::Transparency(Transparency::On),
        Fact::Display(DisplayFact::Scale(1.0)),
        Fact::Gpu(GpuFact::Rebuilt),
        Fact::RenderStopped,
        Fact::PanesMade {
            count: 16,
            took: std::time::Duration::from_micros(800),
        },
    ] {
        super::macos::route(fact, &display);
    }
    assert_eq!(
        heard.try_iter().collect::<Vec<_>>(),
        [
            TerminalFact::Transparency { on: false },
            TerminalFact::Transparency { on: false },
            TerminalFact::Transparency { on: true },
            TerminalFact::Scale { scale: 1.0 },
        ]
    );
}

/// The window's main webview on Tauri's test runtime, whose app manages
/// `core` — a runtime that, as Tauri's own does when it finds no webview
/// for a window, drops an ask for the webview and answers it was taken.
#[cfg(target_os = "macos")]
fn mock_window(
    core: TerminalCore,
) -> (
    tauri::App<tauri::test::MockRuntime>,
    tauri::WebviewWindow<tauri::test::MockRuntime>,
) {
    use tauri::Manager;
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("the app builds on the test runtime");
    app.manage(core);
    let window = tauri::WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
        .build()
        .expect("its main window");
    (app, window)
}

/// The page's web content process dying on macOS is the end of its page
/// life: the views it showed go, as at a new page's claim.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn the_pages_web_content_dying_ends_its_page_life() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, told, _) = recorded(&sessions);
    let (facts, _heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let _attached = calls(&told);
    let (_app, window) = mock_window(core);
    super::macos::web_content_gone(window.as_ref());
    assert_eq!(calls(&told), [Call::Connect]);
}

/// A webview Tauri took the ask for and never handed over is a code, not a
/// silence: the display is not attached, and the log says why.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn a_webview_never_handed_over_is_no_webview() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, _) = recorded(&sessions);
    let (_app, window) = mock_window(core);
    let handed = super::macos::handed_over(&window, |_| ());
    assert!(
        matches!(handed, Err(super::macos::Unattached::NoWebview)),
        "{handed:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_released_terminal_lets_its_view_go_shows_nothing_after_and_says_freed_last() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, told, _) = recorded(&sessions);
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let script = r"printf 'shown\033]2;named\007'; while :; do sleep 0.05; printf .; done";
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    let view = one_view(&core, id);
    hear(&heard, &title(id, "named"));
    assert_eq!(core.release(id), Released::Freed);
    hear(&heard, &TerminalFact::Freed { session: id });
    let after: Vec<Call> = told.try_iter().map(|told| Call::from(&told)).collect();
    let released = after
        .iter()
        .position(|call| call == &Call::Release(view.terminal.view))
        .unwrap_or_else(|| panic!("its view let go: {after:?}"));
    assert!(
        after[released..]
            .iter()
            .all(|call| !matches!(call, Call::Show(..))),
        "no Frame after the release: {after:?}"
    );
    // Its program writes on, and the page lays its view out again: nothing
    // of it is shown or told.
    lay(&core, &[view]);
    std::thread::sleep(QUIET);
    assert_eq!(calls(&told), [Call::Place(holes(&[view]))]);
    assert_eq!(heard.try_recv().ok(), None, "freed is its last word");
    sessions.stop_and_wait(id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_layouts_size_reaches_the_terminals_program() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, _) = recorded(&sessions);
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    // Each answer numbered: a terminal hands out a title only when it is
    // new.
    let script = r#"n=0; printf '\033]2;ready\007'; while read line; do n=$((n+1)); printf '\033]2;%s %s\007' "$n" "$(stty size)"; done"#;
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    hear(&heard, &title(id, "ready"));
    hear(&heard, &TerminalFact::Launched { session: id });
    core.input(id, enter());
    assert_eq!(next_size(&heard, id), "24 80", "the spec's size first");

    lay(&core, &[hole(id, 100, 30)]);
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

/// A window its machine asks nothing of that a test sees: the test tells
/// the machine of it.
struct Unbuilt;

impl keepdeck_window::domain::port::WindowControl for Unbuilt {
    fn build(&self, _: keepdeck_window::domain::frame::Frame) {}

    fn enter_fullscreen(&self) {}
}

/// A program that says, on each line it reads, what it heard — how many
/// sizes, and the size it has — in a title after the number of its answer;
/// "ready" first. Linux's shell ends a read when a size comes, as it does at
/// the end of the input: only a size heard meanwhile tells the two apart.
pub(crate) const SAYS_SIZES: &str = r#"n=0; w=0; trap 'w=$((w+1))' WINCH; printf '\033]2;ready\007'; while :; do h=$w; if read line; then :; elif [ $w -ne $h ]; then continue; else break; fi; n=$((n+1)); printf '\033]2;%s %s %s\007' "$n" "$w" "$(stty size)"; done"#;

/// What `session`'s program says next of what it heard — how many sizes,
/// and the size it has — in a title after the number of its answer.
pub(crate) fn next_heard(facts: &Receiver<TerminalFact>, session: SessionId) -> (u32, String) {
    let title = next_title(facts, session);
    let mut words = title.splitn(3, ' ');
    let (Some(_), Some(sizes), Some(size)) = (words.next(), words.next(), words.next()) else {
        panic!("not a numbered count and size: {title:?}");
    };
    (sizes.parse().expect("a count"), size.to_string())
}

/// Waits until the window's machine says `fact` of its state.
async fn window_says(
    frame: &keepdeck_window::infrastructure::WindowFrame,
    fact: impl Fn(&keepdeck_window::domain::machine::State) -> bool,
) {
    let mut states = frame.state();
    let said = tokio::time::timeout(WAIT, states.wait_for(|at| fact(&at.value))).await;
    // The machine's state let go at once: it publishes under it.
    let said = said.map(|said| said.map(|_| ()));
    assert!(
        matches!(said, Ok(Ok(()))),
        "the window's machine never said so"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_window_is_not_settled_its_program_hears_no_size_and_then_one() {
    use keepdeck_window::domain::frame::{Point, Seen, Size};
    use keepdeck_window::domain::machine::Phase;
    use keepdeck_window::infrastructure::WindowFrame;

    let home = tempfile::tempdir().unwrap();
    let frame = WindowFrame::start_at(home.path(), Arc::new(Unbuilt), Duration::from_millis(50));
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, _) = recorded(&sessions);
    // Linked as the app's setup links them: before the page's claim.
    crate::window_frame::freeze_terminals(&frame, core.clone());
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let (id, _page) = shell(&sessions, &core, 1, SAYS_SIZES).await;
    hear(&heard, &title(id, "ready"));
    hear(&heard, &TerminalFact::Launched { session: id });
    let view = |cols, rows| hole(id, cols, rows);

    // The window is not built yet, so not settled: the last size stands
    // past the wait, and the program hears none.
    for (cols, rows) in [(100, 30), (90, 28), (110, 32)] {
        lay(&core, &[view(cols, rows)]);
    }
    std::thread::sleep(QUIET);
    core.input(id, enter());
    assert_eq!(next_heard(&heard, id), (0, "24 80".into()));
    // Built, it is moving, and still not settled.
    window_says(&frame, |state| state.phase == Phase::Building).await;
    frame.built(Seen {
        at: Point { x: 0.0, y: 0.0 },
        view: Size {
            width: 1000.0,
            height: 700.0,
        },
        page: Size {
            width: 1000.0,
            height: 700.0,
        },
        fullscreen: false,
    });
    window_says(&frame, |state| matches!(state.phase, Phase::Moving { .. })).await;
    core.input(id, enter());
    assert_eq!(next_heard(&heard, id), (0, "24 80".into()), "moving");

    // Settled: the program hears the last size, once.
    window_says(&frame, |state| state.phase().settled).await;
    let deadline = Instant::now() + WAIT;
    loop {
        core.input(id, enter());
        match next_heard(&heard, id) {
            (1, size) if size == "32 110" => break,
            // The size may be read before the program's trap counts it.
            (0, size) if size == "24 80" || size == "32 110" => {}
            other => panic!("not the old size or the last: {other:?}"),
        }
        assert!(Instant::now() < deadline, "the last size never came");
    }
    std::thread::sleep(QUIET);
    core.input(id, enter());
    assert_eq!(next_heard(&heard, id), (1, "32 110".into()), "and no other");
    sessions.stop_and_wait(id).await;
}

/// Poll the open once so it starts, but never collect its reply. The
/// program exits first. Dropping the queued reply has to free the terminal
/// even though the window is still claimed and no stop remains to do.
#[tokio::test]
async fn an_unclaimed_open_releases_its_screen_on_a_live_page() {
    use crate::session_machine::{open, tests::{rig_told, ws}};
    use std::future::{poll_fn, Future};
    use std::task::Poll;

    let rig = rig_told(|_| |_, _| {}).await;
    let (core, _told, _) = recorded(&rig.sessions);
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts).unwrap();
    let lifecycle = rig.lifecycle();
    let cwd = lifecycle.machine().state().borrow().value.world.workspaces[&ws()].primary.path.as_str().to_owned();
    let permit = rig.permit(1).await;
    let spec = SpawnSpec {
        service: None,
        command: Some("/bin/sh".into()),
        args: vec!["-c".into(), "exit 0".into()],
        env: vec![],
        env_defaults: vec![],
        cwd: Some(cwd),
        cols: 80,
        rows: 24,
        secret: None,
        mode: SessionMode::Pane,
        model_choice: None,
        model_delivery: None,
    };
    let mut pending = Box::pin(open(
        &rig.sessions, &lifecycle, permit, LaunchOwner::Pane { pane: PaneId(1) },
        spec, |_| true, crate::session_machine::Output::screens(Arc::new(core.clone())),
    ));
    poll_fn(|cx| {
        assert!(pending.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    }).await;
    let mut states = rig.sessions.machine.state();
    let exited = states.wait_for(|at| at.value.rows.values().any(|row| row.exit_confirmed()));
    let id = SessionId(*tokio::time::timeout(WAIT, exited).await.unwrap().unwrap().value.rows.keys().next().unwrap());
    assert_eq!(core.input(id, enter()), Took::Taken);
    drop(pending);
    tokio::task::spawn_blocking(move || hear(&heard, &TerminalFact::Freed { session: id })).await.unwrap();
    assert_eq!(core.input(id, enter()), Took::NoTerminal);
    assert_eq!(core.release(id), Released::Nothing);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_release_frees_a_terminal_its_program_left_and_then_nothing() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, _) = recorded(&sessions);
    assert_eq!(
        core.release(SessionId(1)),
        Released::Nothing,
        "no claim, no terminal"
    );
    let (facts, _heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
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
    let sessions = SessionMachine::start(STOP_GRACE);
    let pasteboard = Arc::new(Pasteboard::default());
    let window = Box::new(RecordingWindow::new(|_| ()));
    let core = TerminalCore::new(
        sessions.clone(),
        Arc::clone(&pasteboard) as _,
        window,
        Box::new(|_| ()),
    );
    assert_eq!(
        core.copy(SessionId(1), None).await,
        Copied::Nothing,
        "no claim, no terminal"
    );
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let script = r"seq 1 30; printf '\033]2;printed\007'; sleep 30";
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    hear(&heard, &title(id, "printed"));
    let text = numbers(1, 30);
    assert_eq!(
        core.copy(id, None).await,
        Copied::Text {
            lines: 30,
            bytes: text.len() as u32
        }
    );
    assert_eq!(pasteboard.texts(), [text], "on the core's clipboard");
    assert_eq!(
        core.copy(SessionId(99), None).await,
        Copied::Nothing,
        "a session with no terminal"
    );
    sessions.stop_and_wait(id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_limit_the_page_sets_is_what_its_terminals_keep() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let pasteboard = Arc::new(Pasteboard::default());
    let window = Box::new(RecordingWindow::new(|_| ()));
    let core = TerminalCore::new(
        sessions.clone(),
        Arc::clone(&pasteboard) as _,
        window,
        Box::new(|_| ()),
    );
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    core.set_history_limit(5);
    // 40 lines on a screen of 24 rows, the cursor's below them: 17 went
    // into the history, which keeps the last 5.
    let script = r"seq 1 40; printf '\033]2;printed\007'; sleep 30";
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    hear(&heard, &title(id, "printed"));
    let copied = core.copy(id, None).await;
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
            let shown = heard
                .frame
                .as_deref()
                .map(recording::text)
                .unwrap_or_default();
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

    // The core as the page's claim builds it, its facts to `seen`, and its
    // window's display keeping there the latest Frame it is shown.
    let sessions = SessionMachine::start(STOP_GRACE);
    let seen = Arc::new(Seen::default());
    let shows = Arc::clone(&seen);
    let window = RecordingWindow::new(move |told| {
        if let Told::Show(_, frame) = told {
            shows.frame(frame);
        }
    });
    let core = TerminalCore::new(
        sessions.clone(),
        Arc::new(NoClipboard),
        Box::new(window),
        Box::new(|_| ()),
    );
    let facts = Arc::clone(&seen);
    core.claim(theme(), TEXT, Box::new(move |fact| facts.fact(fact)))
        .expect("the terminals start");
    let started = Instant::now();
    let (opened, page) = open(
        &sessions,
        &core,
        1,
        OPENED,
        "/bin/cat",
        &[&path.to_string_lossy()],
    )
    .await;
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
    assert_eq!(
        recording::text(&frame),
        tail,
        "the screen shows the file's tail"
    );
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

#[tokio::test(flavor = "multi_thread")]
async fn an_input_is_taken_by_a_sessions_terminal_and_answered_no_terminal_without_one() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, _) = recorded(&sessions);
    assert_eq!(
        core.input(SessionId(1), enter()),
        Took::NoTerminal,
        "no claim"
    );
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let script =
        r#"printf '\033]2;ready\007'; read line; printf '\033]2;%s\007' "$line"; sleep 30"#;
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    let typed = Input::Text {
        text: "typed".into(),
        submit: true,
        by: Writer::Person,
        view: None,
    };
    assert_eq!(core.input(id, typed), Took::Taken);
    hear(&heard, &title(id, "typed"));
    assert_eq!(core.input(SessionId(99), enter()), Took::NoTerminal);
    sessions.stop_and_wait(id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn launched_entered_and_the_caret_reach_the_page() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, _told, _) = recorded(&sessions);
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let (id, _page) = shell(&sessions, &core, 1, "printf ab; sleep 30").await;
    hear(&heard, &TerminalFact::Launched { session: id });
    let view = ViewId(1);
    lay(&core, &[hole(id, 80, 24)]);
    core.input(id, Input::Focus { view, on: true });
    hear(
        &heard,
        &TerminalFact::Caret {
            view,
            col: 2,
            row: 0,
        },
    );
    core.input(id, enter());
    hear(
        &heard,
        &TerminalFact::Entered {
            session: id,
            entry: Entry::Text,
        },
    );
    sessions.stop_and_wait(id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paste_of_the_pasteboard_reads_the_cores_clipboard() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let pasteboard = Arc::new(Pasteboard::default());
    *lock(&pasteboard.image) = Some("/tmp/shot.png".into());
    let window = Box::new(RecordingWindow::new(|_| ()));
    let core = TerminalCore::new(
        sessions.clone(),
        Arc::clone(&pasteboard) as _,
        window,
        Box::new(|_| ()),
    );
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let script =
        r#"printf '\033]2;ready\007'; read line; printf '\033]2;%s\007' "$line"; sleep 30"#;
    let (id, _page) = shell(&sessions, &core, 1, script).await;
    hear(&heard, &title(id, "ready"));
    core.input(id, Input::Pasteboard { view: None });
    // What it pasted comes back through the terminal's inbox: the Enter
    // after it must wait for it to be written.
    hear(
        &heard,
        &TerminalFact::Entered {
            session: id,
            entry: Entry::Text,
        },
    );
    core.input(id, enter());
    hear(&heard, &title(id, "/tmp/shot.png"));
    sessions.stop_and_wait(id).await;
}

/// The pointer at `x`, `y` CSS px of a view: `button` did `action`, once,
/// nothing held.
fn pointer(action: Action, button: Button, x: f64, y: f64) -> Pointer {
    Pointer {
        at: CssPoint { x, y },
        button,
        action,
        clicks: 1,
        mods: Mods::default(),
    }
}

/// Waits for `view` to be shown a Frame `ok` takes, passing over the rest.
fn shown_such(told: &Receiver<Told>, view: ViewId, ok: impl Fn(&Frame) -> bool) {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match told.recv_timeout(left) {
            Ok(Told::Show(shown, frame)) if shown == view && ok(&frame) => return,
            Ok(_) => {}
            Err(_) => panic!("{view:?} never showed such a Frame"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_scroller_style_reaches_the_page_with_its_track_and_the_views_draw_by_it() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, told, facts_of) = recorded(&sessions);
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let display = facts_of.try_recv().expect("attached");
    let (id, _page) = shell(&sessions, &core, 1, "printf shown; sleep 30").await;
    let view = one_view(&core, id).terminal.view;
    shown_such(&told, view, |frame| frame.bar.track_px == 0);
    let _attached: Vec<TerminalFact> = heard.try_iter().collect();
    display.display(DisplayFact::ScrollerStyle(ScrollerStyle::Legacy));
    hear(
        &heard,
        &TerminalFact::ScrollerStyle {
            style: ScrollerStyle::Legacy,
            track: 15.0,
        },
    );
    // 15 CSS px beside the grid, at the window's scale.
    shown_such(&told, view, |frame| frame.bar.track_px == 30);
    sessions.stop_and_wait(id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pointers_doors_select_copy_and_find_a_link_and_the_page_hears_of_it() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let pasteboard = Arc::new(Pasteboard::default());
    let (tell, told) = channel();
    let window = Box::new(RecordingWindow::new(move |told| {
        let _ = tell.send(told);
    }));
    let core = TerminalCore::new(
        sessions.clone(),
        Arc::clone(&pasteboard) as _,
        window,
        Box::new(|_| ()),
    );
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let (id, _page) = shell(
        &sessions,
        &core,
        1,
        "printf 'hello https://a.b/c'; sleep 30",
    )
    .await;
    let view = one_view(&core, id).terminal.view;
    shown_in(&told, view, "hello https://a.b/c");
    // A cell is 8 × 16 CSS px. Over the URL's second cell, no button held.
    let over = pointer(Action::Move, Button::None, 60.0, 8.0);
    assert_eq!(
        core.input(
            id,
            Input::Pointer {
                view,
                pointer: over
            }
        ),
        Took::Taken
    );
    hear(
        &heard,
        &TerminalFact::Hover {
            view,
            cursor: CursorKind::Pointer,
            link: true,
        },
    );
    let url = Link {
        kind: LinkKind::Url,
        target: "https://a.b/c".into(),
    };
    assert_eq!(
        core.link(id, view, CssPoint { x: 60.0, y: 8.0 }).await,
        Some(url)
    );
    assert_eq!(core.link(SessionId(99), view, over.at).await, None);
    // A drag over `hello`, to the boundary after its last cell.
    for (action, x) in [
        (Action::Down, 1.0),
        (Action::Move, 39.0),
        (Action::Up, 39.0),
    ] {
        let pointer = pointer(action, Button::Left, x, 8.0);
        core.input(id, Input::Pointer { view, pointer });
    }
    hear(&heard, &TerminalFact::Selected { view, has: true });
    assert_eq!(
        core.copy(id, Some(view)).await,
        Copied::Text { lines: 1, bytes: 5 }
    );
    assert_eq!(core.select(id, view, Select::All), Took::Taken);
    core.copy(id, Some(view)).await;
    assert_eq!(pasteboard.texts(), ["hello", "hello https://a.b/c"]);
    assert_eq!(
        core.copy(id, Some(ViewId(9))).await,
        Copied::Nothing,
        "a view that selects nothing"
    );
    assert_eq!(
        core.select(SessionId(99), view, Select::All),
        Took::NoTerminal
    );
    sessions.stop_and_wait(id).await;
}

/// What `view`'s search of the `asked`th Find of `query` tells the page:
/// `count` hits, standing on the `current`th, the screen read whole.
fn counted(view: ViewId, asked: u32, query: &str, count: u32, current: u32) -> TerminalFact {
    TerminalFact::Found {
        view,
        findings: Findings::Counted {
            asked,
            query: query.into(),
            count,
            current: Some(current),
            scanning: false,
            incomplete: false,
        },
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_views_search_is_asked_through_the_core_and_what_it_finds_reaches_the_page() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (core, told, _) = recorded(&sessions);
    let find = |query: &str, asked| Search::Find {
        query: query.into(),
        options: SearchOptions {
            whole_word: true,
            ..SearchOptions::default()
        },
        offered: false,
        asked,
    };
    assert_eq!(
        core.search(SessionId(1), ViewId(1), find("файл", 1)),
        Took::NoTerminal,
        "no claim"
    );
    let (facts, heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let (id, _page) = shell(
        &sessions,
        &core,
        1,
        "printf 'файлы мой файл.\\r\\n(файл) файл_1'; sleep 30",
    )
    .await;
    let view = one_view(&core, id).terminal.view;
    shown_in(&told, view, "файлы мой файл.\n(файл) файл_1");
    // Whole words: «мой файл.» and «(файл)», not «файлы» nor «файл_1».
    assert_eq!(core.search(id, view, find("файл", 1)), Took::Taken);
    hear(&heard, &counted(view, 1, "файл", 2, 1));
    assert_eq!(core.search(id, view, Search::Older), Took::Taken);
    hear(&heard, &counted(view, 1, "файл", 2, 2));
    assert_eq!(core.search(id, view, Search::End), Took::Taken);
    hear(
        &heard,
        &TerminalFact::Found {
            view,
            findings: Findings::Ended { asked: 1 },
        },
    );
    assert_eq!(
        core.search(SessionId(99), view, Search::End),
        Took::NoTerminal
    );
    sessions.stop_and_wait(id).await;
}

/// A window whose display records, and which hands on the terminals the
/// window's scroll events go to: for a test to scroll, as the window's
/// scroll source does.
struct Scrolled {
    recording: RecordingWindow,
    terminals: Sender<Arc<Terminals>>,
}

impl WindowDisplay for Scrolled {
    fn attach(
        &self,
        text: TextSize,
        told: WindowFacts,
        terminals: &Arc<Terminals>,
    ) -> Option<Arc<dyn TerminalDisplay>> {
        let _ = self.terminals.send(Arc::clone(terminals));
        self.recording.attach(text, told, terminals)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wheels_claim_gives_the_held_gesture_to_its_view() {
    let sessions = SessionMachine::start(STOP_GRACE);
    let (tell, told) = channel();
    let (hand, handed) = channel();
    let window = Scrolled {
        recording: RecordingWindow::new(move |told| {
            let _ = tell.send(told);
        }),
        terminals: hand,
    };
    let core = TerminalCore::new(
        sessions.clone(),
        Arc::new(NoClipboard),
        Box::new(window),
        Box::new(|_| ()),
    );
    let (facts, _heard) = sink();
    core.claim(theme(), TEXT, facts)
        .expect("the terminals start");
    let terminals = handed.try_recv().expect("attached");
    let (id, _page) = shell(
        &sessions,
        &core,
        1,
        "i=0; while [ $i -lt 40 ]; do echo \"n $i\"; i=$((i+1)); done; printf end; sleep 30",
    )
    .await;
    let view = one_view(&core, id).terminal.view;
    shown_such(&told, view, |frame| recording::text(frame).ends_with("end"));
    // Two rows of 16 CSS px toward older output: held, no view claimed.
    let touch = |delta_px, phase, ms| ScrollInput {
        delta_px,
        precise: true,
        phase,
        momentum_phase: Phase::None,
        at: Duration::from_millis(ms),
        mods: Mods::default(),
    };
    terminals.scroll(touch(0.0, Phase::Began, 1000));
    terminals.scroll(touch(32.0, Phase::Changed, 1100));
    std::thread::sleep(QUIET);
    assert!(
        !told
            .try_iter()
            .any(|told| matches!(told, Told::Show(shown, _) if shown == view)),
        "nothing scrolled before the claim"
    );
    core.wheel(view, CssPoint { x: 8.0, y: 8.0 });
    // The screen shows rows 17 to 40; two rows above it, row 15: n 15.
    shown_such(&told, view, |frame| {
        recording::text(frame).lines().next() == Some("n 15")
    });
    sessions.stop_and_wait(id).await;
}
