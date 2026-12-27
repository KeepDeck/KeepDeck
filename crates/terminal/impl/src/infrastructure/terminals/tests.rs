//! The terminals on real threads, in real time: what each hands out,
//! writes to its PTY and shows on a display that records what it is told,
//! and when. A view of the display's is known by the number of the session
//! it is laid out with in these tests — view 1 shows A, view 2 B — unless a
//! test moves it. Each test waits for what it expects. What must not come
//! has not come once everything given before is handled; only what a timer
//! would bring is listened for, a little past the machines' timers.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use keepdeck_lifecycle_api::SessionId;
use keepdeck_terminal_api::{HoleForm, StageArea};
use keepdeck_vt::{Fact, LineNo, Mods, RowId};

use super::{Credit, HistorySetup, OpenError, Out, Terminals, Took, OUTPUT_IN_FLIGHT};
use crate::domain::clipboard::{Clipboard, Copied, Reply};
use crate::domain::display::{Drawn, FrameSource, ScrollerStyle, TerminalDisplay};
use crate::domain::frame::{Caret, CellText, CursorShape, Frame};
use crate::domain::gesture::{CssPoint, Phase, ScrollInput};
use crate::domain::keys::{Dropped, Entry, Input, Press, PressKey, Writer};
use crate::domain::layout::{
    CssRect, Epoch, Layout, Listed, Measure, Placed, ViewId, ViewTerminal,
};
use crate::domain::metrics::CellMetrics;
use crate::domain::packing::{Kind, Priority, Sender as PackingSender};
use crate::domain::scroll::GESTURE_END_TIMEOUT;
use crate::domain::terminal::{FreezeBy, Grid, PtyWriter, Waits, WAITS};
use crate::domain::theme::{Rgba, TerminalTheme};
use crate::domain::views::BLINK;
use crate::domain::window::overload::HOLD_WAIT;
use crate::domain::window::MOST_BEYOND_WINDOW_BYTES;
use crate::infrastructure::lock;
use crate::infrastructure::packer::Reserved;
use crate::infrastructure::spill_file::tests::TemporaryDir;

pub(super) const A: SessionId = SessionId(1);
const B: SessionId = SessionId(2);
pub(super) const GRID: Grid = Grid { cols: 20, rows: 5 };

/// How long something expected may take to come.
pub(super) const WAIT: Duration = Duration::from_secs(2);
/// How long something that must not come is listened for, when no wait of
/// the terminals' brings it.
const QUIET: Duration = Duration::from_millis(300);

/// A wait of a terminal's in a test that sees it end, or listens past it.
const SHORT: Duration = Duration::from_millis(30);
/// One in a test that shows something does not wait for it: far past
/// [`WAIT`].
const LONG: Duration = Duration::from_secs(60);

/// The opening of a synchronized update, and its close.
pub(super) const OPEN: &str = "\x1b[?2026h";
pub(super) const CLOSE: &str = "\x1b[?2026l";

pub(super) fn theme() -> TerminalTheme {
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

/// The answer to a primary device attributes query (`ESC [ c`).
pub(super) const DA1: &[u8] = b"\x1b[?1;2c";

/// What a terminal said: through the outlet, to its PTY, or to the display.
#[derive(Debug, PartialEq)]
pub(super) enum Said {
    Out(Out),
    /// Bytes written to its program.
    Wrote(Vec<u8>),
    /// The size its program is to hear.
    Sized(Grid),
    /// A view's latest Frame.
    Shown(Arc<Frame>),
    /// A view let go.
    Released,
    /// A view the page let go, forgotten.
    Forgot,
    /// A new page life.
    Connected,
    /// The page's layout, placed.
    Placed(Layout),
}

/// What was heard: from whom — a session, or the view of its number — what,
/// and when.
pub(super) struct Heard {
    session: SessionId,
    pub(super) said: Said,
    at: Instant,
}

/// What runs first on each thing said: to make it fail, or slow.
type First = Arc<dyn Fn(SessionId, &Said) + Send + Sync>;

/// Where what is said is heard: first `first` runs on it, then it is told.
#[derive(Clone)]
pub(super) struct Line {
    tell: Sender<Heard>,
    first: First,
}

impl Line {
    /// What is said, told to `tell` as it is.
    pub(super) fn to(tell: Sender<Heard>) -> Line {
        Line {
            tell,
            first: Arc::new(|_, _| ()),
        }
    }

    pub(super) fn say(&self, session: SessionId, said: Said) {
        (self.first)(session, &said);
        let _ = self.tell.send(Heard {
            session,
            said,
            at: Instant::now(),
        });
    }
}

/// A terminal's PTY, heard with what the terminals hand out, in the order
/// the feeder says it.
pub(super) struct Pty {
    session: SessionId,
    line: Line,
}

impl Pty {
    /// `session`'s, heard on `line`.
    pub(super) fn on(session: SessionId, line: Line) -> Pty {
        Pty { session, line }
    }
}

impl PtyWriter for Pty {
    fn write(&self, bytes: Vec<u8>) {
        self.line.say(self.session, Said::Wrote(bytes));
    }

    fn resize(&self, grid: Grid) {
        self.line.say(self.session, Said::Sized(grid));
    }
}

/// A display that records what it is told of each view, as said by the
/// session of the view's number, and of the page. It draws each Frame as it
/// is shown one, whole: the time a real display takes until its next
/// refresh, a glide's cut then, and a hidden view's lack of panes are not
/// here.
pub(super) struct Recorder {
    line: Line,
    /// The last Frame each view was shown, until it is forgotten.
    drawn: Mutex<BTreeMap<ViewId, Drawn>>,
}

impl Recorder {
    /// One that says what it is told on `line`, no view shown yet.
    pub(super) fn on(line: Line) -> Recorder {
        Recorder {
            line,
            drawn: Mutex::default(),
        }
    }
}

/// A view no test lays out.
const UNLISTED: ViewId = ViewId(u64::MAX);

/// Who a new page life and a layout are heard from.
const PAGE: SessionId = SessionId(0);

impl TerminalDisplay for Recorder {
    fn connect(&self) {
        lock(&self.drawn).clear();
        self.line.say(PAGE, Said::Connected);
    }

    fn place(&self, layout: Layout) {
        self.line.say(PAGE, Said::Placed(layout));
    }

    fn show(&self, view: ViewId, frame: Arc<Frame>, source: FrameSource) {
        let drawn = Drawn {
            frame: Arc::clone(&frame),
            source,
        };
        lock(&self.drawn).insert(view, drawn);
        self.line.say(SessionId(view.0), Said::Shown(frame));
    }

    fn release(&self, view: ViewId) {
        lock(&self.drawn).remove(&view);
        self.line.say(SessionId(view.0), Said::Released);
    }

    fn forget(&self, view: ViewId) {
        lock(&self.drawn).remove(&view);
        self.line.say(SessionId(view.0), Said::Forgot);
    }

    fn drawn(&self, view: ViewId) -> Option<Drawn> {
        lock(&self.drawn).get(&view).cloned()
    }
}

/// The clipboard the terminals write — every text, in order — and read:
/// what it holds, answered on a thread of its own, as the app's is.
#[derive(Default)]
pub(super) struct Pasteboard {
    written: Mutex<Vec<String>>,
    holds: Mutex<Holds>,
    /// The threads that answer the reads asked so far.
    reads: Mutex<Vec<thread::JoinHandle<()>>>,
}

/// What the pasteboard holds for a read: a text, and an image's file.
#[derive(Clone, Default)]
struct Holds {
    text: Option<String>,
    image: Option<String>,
}

impl Clipboard for Pasteboard {
    fn write(&self, text: String) {
        lock(&self.written).push(text);
    }

    fn text(&self, reply: Reply) {
        let text = lock(&self.holds).text.clone();
        self.answer(reply, text);
    }

    fn image_file(&self, reply: Reply) {
        let image = lock(&self.holds).image.clone();
        self.answer(reply, image);
    }
}

impl Pasteboard {
    /// `reply` told `found` on a thread of its own.
    fn answer(&self, reply: Reply, found: Option<String>) {
        lock(&self.reads).push(thread::spawn(move || reply(found)));
    }

    /// Waits until every read asked so far is answered. Whether one was
    /// asked since the last time.
    fn answered(&self) -> bool {
        let reads = std::mem::take(&mut *lock(&self.reads));
        let asked = !reads.is_empty();
        for read in reads {
            read.join().expect("the read's thread");
        }
        asked
    }

    /// The texts written so far.
    pub(super) fn texts(&self) -> Vec<String> {
        lock(&self.written).clone()
    }

    /// The pasteboard holds `text` and an image saved to `image`.
    fn holds(&self, text: Option<&str>, image: Option<&str>) {
        *lock(&self.holds) = Holds {
            text: text.map(Into::into),
            image: image.map(Into::into),
        };
    }
}

/// Everything the terminals hand out, write and show, kept by session until
/// a test asks — but that a terminal is launched, and what its views say
/// of the pointer, which are kept apart.
struct Ears {
    heard: Receiver<Heard>,
    kept: Vec<Heard>,
    /// Each word that a terminal is launched, by its session.
    launched: Vec<SessionId>,
    /// Each word of a view's selection or of what the pointer shows over
    /// it, in order.
    pointed: Vec<Out>,
    /// What each PTY made here says through.
    line: Line,
    /// What went on the clipboard.
    pasteboard: Arc<Pasteboard>,
}

impl Ears {
    /// `session`'s PTY, heard here.
    fn pty(&self, session: SessionId) -> Box<dyn PtyWriter> {
        Box::new(Pty::on(session, self.line.clone()))
    }

    /// The next thing `session` hands out within `within`.
    fn next(&mut self, session: SessionId, within: Duration) -> Option<Heard> {
        if let Some(at) = self.kept.iter().position(|heard| heard.session == session) {
            return Some(self.kept.remove(at));
        }
        let end = Instant::now() + within;
        loop {
            let left = end.checked_duration_since(Instant::now())?;
            let heard = self.heard.recv_timeout(left).ok()?;
            let Some(heard) = self.apart(heard) else {
                continue;
            };
            if heard.session == session {
                return Some(heard);
            }
            self.kept.push(heard);
        }
    }

    /// `heard`, unless it is one of the words kept apart, which it joins.
    fn apart(&mut self, heard: Heard) -> Option<Heard> {
        match heard.said {
            Said::Out(Out::Launched) => self.launched.push(heard.session),
            Said::Out(out @ (Out::Selected { .. } | Out::Hovered { .. })) => self.pointed.push(out),
            _ => return Some(heard),
        }
        None
    }

    /// Everything given to the terminals so far is handled, and what they
    /// said of it kept: each one let go has ended its feeder, and each one
    /// open has answered a question asked after it all — the link in a view
    /// no layout listed, which finds none and changes nothing. A read of
    /// the pasteboard comes back through the inbox, so it is waited for and
    /// the question asked again. Not what comes later by itself: a timer's
    /// event, which [`Ears::silent_past`] listens for, what the gesture's thread
    /// has still to send, or the chunk a search reads next.
    fn handled(&mut self, terminals: &Terminals) {
        loop {
            let open: Vec<SessionId> = lock(&terminals.table).feeders.keys().copied().collect();
            assert!(
                running_comes_to(terminals, open.len()),
                "each one let go ends"
            );
            for session in open {
                let (done, answered) = mpsc::channel();
                let point = CssPoint { x: 0.0, y: 0.0 };
                terminals.link(session, UNLISTED, point, move |_| {
                    let _ = done.send(());
                });
                answered.recv_timeout(WAIT).expect("the feeder answers");
            }
            if !self.pasteboard.answered() {
                break;
            }
        }
        while let Ok(heard) = self.heard.try_recv() {
            let heard = self.apart(heard);
            self.kept.extend(heard);
        }
    }

    /// Everything `session` said and no test took yet, once all that was
    /// given to the terminals is handled ([`Ears::handled`]).
    fn all_said(&mut self, terminals: &Terminals, session: SessionId) -> Vec<Said> {
        self.handled(terminals);
        let kept = std::mem::take(&mut self.kept).into_iter();
        let (said, others) = kept.partition(|heard| heard.session == session);
        self.kept = others;
        Vec::into_iter(said).map(|heard| heard.said).collect()
    }

    /// Nothing more from `session` once all that was given to the terminals
    /// is handled ([`Ears::handled`]).
    #[track_caller]
    fn nothing_more(&mut self, terminals: &Terminals, session: SessionId) {
        let said = self.all_said(terminals, session);
        assert!(said.is_empty(), "nothing more, but {said:?}");
    }

    /// The next thing `session` hands out, which must come.
    fn expect(&mut self, session: SessionId) -> Heard {
        self.next(session, WAIT).expect("it comes")
    }

    /// The next Frame `session`'s view is shown, which must come next, and
    /// when.
    fn frame(&mut self, session: SessionId) -> (Arc<Frame>, Instant) {
        let heard = self.expect(session);
        match heard.said {
            Said::Shown(frame) => (frame, heard.at),
            other => panic!("a Frame, not {other:?}"),
        }
    }

    /// Nothing more from `session` well past `wait`: for what a timer of
    /// that length would bring by itself, after everything given is
    /// handled.
    #[track_caller]
    fn silent_past(&mut self, session: SessionId, wait: Duration) {
        if let Some(heard) = self.next(session, 4 * wait) {
            panic!("nothing more, but {:?}", heard.said);
        }
    }
}

/// Terminals that wait as the app's do, on a display that records, where
/// `first` runs on each thing handed out, written or shown — to make it
/// fail, or slow — and what they hand out.
fn terminals_with(first: impl Fn(SessionId, &Said) + Send + Sync + 'static) -> (Terminals, Ears) {
    terminals_of_waits(WAITS, BLINK, first)
}

/// The same, each screen keeping `history` rows of history, written to the
/// disk under `path` when one is given.
fn terminals_in(
    history: usize,
    path: Option<PathBuf>,
    first: impl Fn(SessionId, &Said) + Send + Sync + 'static,
) -> (Terminals, Ears) {
    let history = HistorySetup {
        rows: history,
        path,
    };
    made(history, WAITS, BLINK, first)
}

/// Terminals that wait as `waits` says.
fn terminals_waiting(waits: Waits) -> (Terminals, Ears) {
    terminals_of_waits(waits, BLINK, |_, _| ())
}

/// [`terminals_with`], waiting as `waits` says and blinking every `blink`.
fn terminals_of_waits(
    waits: Waits,
    blink: Duration,
    first: impl Fn(SessionId, &Said) + Send + Sync + 'static,
) -> (Terminals, Ears) {
    let history = HistorySetup {
        rows: 1000,
        path: None,
    };
    made(history, waits, blink, first)
}

/// Terminals that keep `history`, wait and blink so, and what they hand out.
fn made(
    history: HistorySetup,
    waits: Waits,
    blink: Duration,
    first: impl Fn(SessionId, &Said) + Send + Sync + 'static,
) -> (Terminals, Ears) {
    let (tell, heard) = mpsc::channel();
    let line = Line {
        tell,
        first: Arc::new(first),
    };
    let outlet = line.clone();
    let pasteboard = Arc::new(Pasteboard::default());
    let clipboard = Arc::clone(&pasteboard);
    let terminals = Terminals::new_with_history(
        theme(),
        history,
        waits,
        blink,
        clipboard,
        |_| Vec::new(),
        move |session, out| {
            outlet.say(session, Said::Out(out));
        },
    )
    .expect("the packer's thread");
    terminals.attach(Arc::new(Recorder::on(line.clone())));
    // The display's cell, which every view is counted in, and scrollbars
    // beside the grid, always shown: no fade draws a view anew.
    terminals.metrics(CELL, SCALE);
    terminals.scroller(ScrollerStyle::Legacy);
    (
        terminals,
        Ears {
            heard,
            kept: Vec::new(),
            launched: Vec::new(),
            pointed: Vec::new(),
            line,
            pasteboard,
        },
    )
}

fn terminals() -> (Terminals, Ears) {
    terminals_with(|_, _| ())
}

/// How long the display takes over each of a slow terminal's Frames: a
/// feeder that lags behind its program, made exact.
const SLOW: Duration = Duration::from_millis(10);

/// Terminals whose display takes [`SLOW`] over each of A's Frames.
fn terminals_with_a_slow() -> (Terminals, Ears) {
    terminals_with(|session, said| {
        if session == A && matches!(said, Said::Shown(_)) {
            thread::sleep(SLOW);
        }
    })
}

/// A view as a test lays it out: the terminal it shows, and the size in
/// cells of its hole, which holds it on [`CELL`]'s cells beside a scrollbar
/// beside the grid.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hole {
    pub(super) terminal: ViewTerminal,
    pub(super) grid: Grid,
}

impl Hole {
    /// The same hole, as view `view`'s.
    pub(super) fn as_view(self, view: u64) -> Hole {
        Hole {
            terminal: ViewTerminal {
                view: ViewId(view),
                ..self.terminal
            },
            ..self
        }
    }

    /// The same hole, the person's input through it reaching the program
    /// or not.
    fn input(self, on: bool) -> Hole {
        Hole {
            terminal: ViewTerminal {
                input: on,
                ..self.terminal
            },
            ..self
        }
    }

    /// Its box, from the page's top-left: its grid of [`CELL`]'s cells at
    /// [`SCALE`], and the track beside it.
    fn rect(&self) -> CssRect {
        let points = |px: u32, cells: u16| f64::from(px) / SCALE * f64::from(cells);
        CssRect {
            x: 0.0,
            y: 0.0,
            width: points(CELL.width, self.grid.cols) + ScrollerStyle::Legacy.track(),
            height: points(CELL.height, self.grid.rows),
        }
    }

    /// The view as its terminal is told of it: counted from its box.
    pub(super) fn listed(&self) -> Listed {
        let CssRect { width, height, .. } = self.rect();
        Listed {
            view: self.terminal.view,
            measure: Measure::Rect { width, height },
            input: self.terminal.input,
        }
    }
}

/// The view of `session`'s number, in a hole of `grid`, showing it.
pub(super) fn view(session: SessionId, grid: Grid) -> Hole {
    Hole {
        terminal: ViewTerminal {
            view: ViewId(session.0),
            session,
            form: None,
            input: true,
        },
        grid,
    }
}

/// The views of `listed`, as the page lists them with their terminals.
pub(super) fn terminals_of(listed: &[Hole]) -> Vec<ViewTerminal> {
    listed.iter().map(|each| each.terminal).collect()
}

/// The page's layout of `listed`, each view in its hole.
pub(super) fn holes(listed: &[Hole]) -> Layout {
    let shown = listed
        .iter()
        .map(|each| Placed {
            view: each.terminal.view,
            rect: each.rect(),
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

/// `listed` laid out as the page lays it out: in its holes.
fn lay(terminals: &Terminals, listed: &[Hole]) {
    terminals.layout(holes(listed), &terminals_of(listed));
}

/// `sessions` laid out, each in the view of its number at [`GRID`], and the
/// Frame each view is first shown taken.
fn laid_out(terminals: &Terminals, ears: &mut Ears, sessions: &[SessionId]) {
    let views: Vec<Hole> = sessions.iter().map(|&s| view(s, GRID)).collect();
    lay(terminals, &views);
    for &session in sessions {
        let _ = ears.frame(session);
    }
}

/// Whether the feeders still running — each holds the outlet beside the
/// table — come down to `count` within [`WAIT`].
fn running_comes_to(terminals: &Terminals, count: usize) -> bool {
    let end = Instant::now() + WAIT;
    while Arc::strong_count(&terminals.common.out) - 1 != count {
        if Instant::now() > end {
            return false;
        }
        thread::sleep(Duration::from_millis(1));
    }
    true
}

/// The text a Frame shows, its rows' trailing blanks dropped.
pub(super) fn text(frame: &Frame) -> String {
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

fn bytes(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

fn paste(text: &str, submit: bool) -> Input {
    Input::Paste {
        text: text.to_string(),
        submit,
        by: Writer::Person,
    }
}

/// The word that the person's text was written.
fn entered_text() -> Said {
    Said::Out(Out::Entered(Entry::Text))
}

/// The display's cell: 8×10 px at 2×, so a row of 5 points.
pub(super) const CELL: CellMetrics = CellMetrics {
    width: 8,
    height: 10,
};
pub(super) const SCALE: f64 = 2.0;

/// A trackpad's scroll event of `delta` points toward older output, in
/// `phase`, `ms` ms after the machine started.
fn touch(delta: f64, phase: Phase, ms: u64) -> ScrollInput {
    ScrollInput {
        delta_px: delta,
        precise: true,
        phase,
        momentum_phase: Phase::None,
        at: Duration::from_millis(ms),
        mods: Mods::default(),
    }
}

/// A gesture over `view` begun at `from` ms that moves `points` toward
/// older output with `mods` held, `after` ms after it began, then claimed
/// by the page for that view: the claim is what scrolls it — that nothing
/// does before is the gesture's own rule, tested beside it.
fn up(terminals: &Terminals, view: ViewId, points: f64, mods: Mods, from: u64, after: u64) {
    terminals.scroll(touch(0.0, Phase::Began, from));
    terminals.scroll(ScrollInput {
        mods,
        ..touch(points, Phase::Changed, from + after)
    });
    terminals.claim(view, CssPoint { x: 1.0, y: 1.0 });
}

/// Every gesture made so far is handled by the gesture's thread, and what
/// it asked of a view is in that terminal's inbox: a later one scrolled B's
/// view two rows, which is shown. B is open and laid out, with a history.
fn gestures_handled(terminals: &Terminals, ears: &mut Ears) {
    up(terminals, ViewId(B.0), 10.0, Mods::default(), 100_000, 300);
    let _ = ears.frame(B);
    terminals.scroll(touch(0.0, Phase::Ended, 100_310));
}

/// A gesture over A's view that moves 10 points — two rows — toward older
/// output, `after` ms after it began at 1 s.
fn two_rows_up(terminals: &Terminals, after: u64) {
    up(terminals, ViewId(A.0), 10.0, Mods::default(), 1000, after);
}

fn wrote(bytes: &[u8]) -> Said {
    Said::Wrote(bytes.to_vec())
}

/// Lines `numbers`, one row each.
pub(super) fn lines(numbers: Range<usize>) -> Vec<u8> {
    let text: String = numbers.map(|n| format!("line {n}\r\n")).collect();
    text.into_bytes()
}

#[test]
fn each_terminal_shows_its_own_output_and_each_piece_its_own_frame() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    assert_eq!(terminals.open(A, GRID, ears.pty(A)), Err(OpenError::Open));
    laid_out(&terminals, &mut ears, &[A, B]);
    terminals.output(A, bytes("one"));
    terminals.output(B, bytes("bee"));
    terminals.output(A, bytes(" two"));
    assert_eq!(text(&ears.frame(A).0), "one", "no wait for more");
    assert_eq!(text(&ears.frame(A).0), "one two");
    assert_eq!(text(&ears.frame(B).0), "bee");
    ears.nothing_more(&terminals, A);
    ears.nothing_more(&terminals, B);
}

#[test]
fn a_terminal_no_view_shows_answers_and_reports_and_shows_nothing() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, bytes("hidden\x1b[c\x1b]2;named\x07"));
    assert_eq!(ears.expect(A).said, wrote(DA1), "its query answered");
    assert_eq!(
        ears.expect(A).said,
        Said::Out(Out::Fact(Fact::Title("named".into()))),
        "its report handed out"
    );
    ears.nothing_more(&terminals, A);
    // Laid out, it is drawn as its screen stands; hidden again, no more.
    laid_out(&terminals, &mut ears, &[A]);
    lay(&terminals, &[]);
    terminals.output(A, bytes(" more"));
    ears.nothing_more(&terminals, A);
}

/// What the display is told, as a test reads its order: a layout placed
/// with the views it lets go, a view's Frame shown, a view let go with its
/// terminal, a view the page let go forgotten.
#[derive(Debug, PartialEq)]
enum Told {
    Placed(Vec<ViewId>),
    Shown(u64),
    Released(u64),
    Forgot(u64),
}

#[test]
fn a_view_let_go_is_forgotten_on_the_display_in_its_layout_s_step_and_shows_nothing_after() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let (terminals, mut ears) = terminals_with({
        let told = Arc::clone(&told);
        move |session, said| {
            let call = match said {
                Said::Placed(layout) => Told::Placed(layout.gone.clone()),
                Said::Shown(_) => Told::Shown(session.0),
                Said::Released => Told::Released(session.0),
                Said::Forgot => Told::Forgot(session.0),
                _ => return,
            };
            lock(&told).push(call);
        }
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    // Views 1 and 2 both show A.
    let second = view(A, GRID).as_view(2);
    lay(&terminals, &[view(A, GRID), second]);
    let _ = ears.frame(A);
    let _ = ears.frame(B);
    // Its program hears the focus, which view 2 takes.
    terminals.output(A, bytes("\x1b[?1004h"));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[O"));
    let _ = ears.frame(A);
    let _ = ears.frame(B);
    terminals.input(
        A,
        Input::Focus {
            view: ViewId(2),
            on: true,
        },
    );
    let _ = ears.frame(B);
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[I"));
    assert!(matches!(ears.expect(A).said, Said::Out(Out::Caret { .. })));
    lock(&told).clear();
    // The page lets view 2 go.
    let listed = [view(A, GRID)];
    let mut layout = holes(&listed);
    layout.gone = vec![ViewId(2)];
    terminals.layout(layout, &terminals_of(&listed));
    assert_eq!(ears.expect(B).said, Said::Forgot, "view 2 forgotten");
    assert_eq!(
        ears.expect(A).said,
        wrote(b"\x1b[O"),
        "A forgot view 2, and the focus with it"
    );
    terminals.output(A, bytes("more"));
    assert_eq!(text(&ears.frame(A).0), "more", "view 1 still shows A");
    ears.nothing_more(&terminals, B);
    assert_eq!(
        lock(&told)[..],
        [
            Told::Placed(vec![ViewId(2)]),
            Told::Forgot(2),
            Told::Shown(1)
        ],
        "forgotten right after its layout is placed, and nothing shown in it after"
    );
    // A released lets go of view 1 alone: view 2 is not let go again.
    terminals.release(A);
    assert_eq!(ears.expect(A).said, Said::Released);
    assert_eq!(ears.expect(A).said, Said::Out(Out::Freed));
    ears.nothing_more(&terminals, B);
}

#[test]
fn a_claim_naming_a_view_let_go_leaves_the_gesture_to_the_next_claim() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    terminals.output(A, lines(0..30));
    laid_out(&terminals, &mut ears, &[A, B]);
    // The page lets view 2 go.
    let listed = [view(A, GRID)];
    let mut layout = holes(&listed);
    layout.gone = vec![ViewId(B.0)];
    terminals.layout(layout, &terminals_of(&listed));
    assert_eq!(ears.expect(B).said, Said::Forgot, "view 2 forgotten");
    // A gesture held for the page's claim; a late claim names view 2.
    terminals.scroll(touch(0.0, Phase::Began, 1000));
    terminals.scroll(touch(10.0, Phase::Changed, 1300));
    terminals.claim(ViewId(B.0), CssPoint { x: 1.0, y: 1.0 });
    // The claim of the view still shown takes it.
    terminals.claim(ViewId(A.0), CssPoint { x: 1.0, y: 1.0 });
    assert_eq!(
        text(&ears.frame(A).0).lines().next(),
        Some("line 24"),
        "two rows above the screen"
    );
    // The gesture's thread had the late claim before this one.
    ears.nothing_more(&terminals, B);
}

#[test]
fn a_view_moved_to_another_terminal_is_shown_only_by_it() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    terminals.output(B, bytes("bee"));
    laid_out(&terminals, &mut ears, &[A]);
    // View 1 moves to B, listed again with A after it: the first listing wins.
    let moved = view(B, GRID).as_view(A.0);
    lay(&terminals, &[moved, view(A, GRID)]);
    assert_eq!(text(&ears.frame(A).0), "bee", "B's screen in view 1");
    terminals.output(A, bytes("aye"));
    ears.nothing_more(&terminals, A);
    terminals.output(B, bytes(" two"));
    assert_eq!(text(&ears.frame(A).0), "bee two");
    // A lets go of no view B shows — its last word alone; B lets go of its
    // own, then says its own.
    terminals.release(A);
    assert_eq!(ears.expect(A).said, Said::Out(Out::Freed));
    ears.nothing_more(&terminals, A);
    terminals.release(B);
    assert_eq!(ears.expect(A).said, Said::Released);
    assert_eq!(ears.expect(B).said, Said::Out(Out::Freed));
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_view_let_go_is_forgotten_by_the_terminal_it_was_moved_from_too() {
    // View 3, heard as its own number, shows A first.
    const C: SessionId = SessionId(3);
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    let on = |session| view(session, GRID).as_view(C.0);
    lay(&terminals, &[on(A)]);
    let _ = ears.frame(C);
    // A's program hears the focus, which view 3 takes.
    terminals.output(A, bytes("\x1b[?1004h"));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[O"));
    let _ = ears.frame(C);
    terminals.input(
        A,
        Input::Focus {
            view: ViewId(C.0),
            on: true,
        },
    );
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[I"));
    assert!(matches!(ears.expect(A).said, Said::Out(Out::Caret { .. })));
    let _ = ears.frame(C);
    // View 3 moves to B. A retains the hidden row, but its program loses
    // focus as soon as the view stops taking input.
    lay(&terminals, &[on(B)]);
    let _ = ears.frame(C);
    assert_eq!(ears.all_said(&terminals, A), [wrote(b"\x1b[O")]);
    // The page lets view 3 go while routed to B. No second focus loss.
    let mut layout = holes(&[]);
    layout.gone = vec![ViewId(C.0)];
    terminals.layout(layout, &[]);
    assert_eq!(ears.expect(C).said, Said::Forgot);
    ears.nothing_more(&terminals, A);
    ears.nothing_more(&terminals, B);

    // The routes reject a retired id. Probe A's feeder directly: if A
    // missed Gone, listing its old row would restore the program's focus.
    let listed = super::views::Event::Laid(vec![on(A).listed()]);
    assert_eq!(terminals.take(A, super::Inbound::View(listed)), Took::Taken);
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_view_shows_the_terminal_at_its_own_height_and_the_first_listed_sizes_it() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        settle: SHORT,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, lines(0..9));
    let tall = Grid { rows: 8, ..GRID };
    let short = Grid { rows: 3, ..GRID };
    // View 1 sizes A; view 2, listed after it, shows A at its own height.
    let second = view(A, short).as_view(B.0);
    lay(&terminals, &[view(A, tall), second]);
    // Each view is drawn at once, the screen as it stands under its history.
    let (first, _) = ears.frame(A);
    assert_eq!(first.rows.len(), 8, "A's 8 rows");
    assert_eq!(text(&first).lines().next(), Some("line 2"));
    let cut = text(&ears.frame(B).0);
    assert_eq!(
        cut, "line 7\nline 8",
        "the screen's last 3 rows, the cursor's empty"
    );
    let heard = ears.expect(A);
    assert_eq!(
        heard.said,
        Said::Sized(tall),
        "the program hears the first's size"
    );
    // The screen takes it with the program, and both views are drawn again.
    let (grown, _) = ears.frame(A);
    assert_eq!(grown.rows.len(), 8);
    assert_eq!(
        text(&grown).lines().next(),
        Some("line 2"),
        "grown, the screen took back lines of its history"
    );
    assert_eq!(text(&ears.frame(B).0), cut);
    ears.silent_past(A, SHORT);
    ears.nothing_more(&terminals, B);
}

#[test]
fn a_view_of_another_width_shows_the_history_reflowed_and_the_screen_cut() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        settle: SHORT,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    // A line of 30 cells, six lines, and 12 cells the cursor ends: the long
    // line and two lines leave A's five rows.
    let mut output = bytes(&"x".repeat(30));
    output.extend(b"\r\n");
    output.extend(lines(0..6));
    output.extend(bytes("0123456789AB"));
    terminals.output(A, output);
    // View 1 sizes A as it is; view 2 shows A 8 columns wide, 12 rows tall.
    let second = view(A, Grid { cols: 8, rows: 12 }).as_view(B.0);
    lay(&terminals, &[view(A, GRID), second]);
    let (first, _) = ears.frame(A);
    assert!(first.rows.iter().all(|row| row.cells.len() == 20));
    let (narrow, _) = ears.frame(B);
    assert!(narrow.rows.iter().all(|row| row.cells.len() == 8));
    assert_eq!(
        text(&narrow),
        "xxxxxxxx\nxxxxxxxx\nxxxxxxxx\nxxxxxx\nline 0\nline 1\n\
         line 2\nline 3\nline 4\nline 5\n01234567",
        "the history laid out at 8, the screen cut"
    );
    assert_eq!(narrow.cursor, None, "the cursor past the cut");
    // The program hears no size: A's is the first view's.
    ears.silent_past(A, SHORT);
    ears.nothing_more(&terminals, B);
}

#[test]
fn a_pinned_view_of_another_width_stays_on_its_line_under_output() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, lines(0..30));
    // View 2 shows A 4 columns wide: a line of 7 cells takes two rows.
    let second = view(A, Grid { cols: 4, rows: 5 }).as_view(B.0);
    lay(&terminals, &[view(A, GRID), second]);
    let _ = ears.frame(A);
    let _ = ears.frame(B);
    // Two rows up, at 33 points a second: no glide.
    up(&terminals, ViewId(B.0), 10.0, Mods::default(), 1000, 300);
    let (scrolled, _) = ears.frame(B);
    assert!(scrolled.rows.iter().all(|row| row.cells.len() == 4));
    let top = scrolled.rows[0].id;
    // Seated at 4 columns, the two rows are line 25's; at the screen's 20
    // they would be lines 24 and 25.
    let line_25 = RowId {
        line: LineNo(25),
        sub: 0,
    };
    assert_eq!(top, line_25, "scrolled by the rows of its own width");
    terminals.output(A, lines(30..33));
    let _ = ears.frame(A);
    let (after, _) = ears.frame(B);
    // The lines that left the screen are laid out at 4 now, below it.
    assert_eq!(after.rows[0].id, top, "the same row at its top");
}

/// Everything `session` said by the time all it was given is handled,
/// Frames aside — none of which may come last.
fn said_but_frames(terminals: &Terminals, ears: &mut Ears, session: SessionId) -> Vec<Said> {
    let said = ears.all_said(terminals, session);
    assert!(
        !matches!(said.last(), Some(Said::Shown(_))),
        "a Frame after the rest: {said:?}"
    );
    said.into_iter()
        .filter(|said| !matches!(said, Said::Shown(_)))
        .collect()
}

#[test]
fn a_page_life_s_end_frees_every_terminal_after_its_backlog_and_spares_one_opened_after() {
    const C: SessionId = SessionId(3);
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    terminals.exited(B);
    laid_out(&terminals, &mut ears, &[A, B]);
    let _placed = ears.expect(PAGE);
    terminals.output(A, bytes("last\x1b]2;named\x07"));
    terminals.page_gone();
    assert_eq!(
        ears.expect(PAGE).said,
        Said::Connected,
        "the display forgets its own"
    );
    // Each reads what came before — whether its Frame still shows is the
    // race with the end — and its last word is that it is freed: no view
    // of it is routed any more to be let go.
    let said = said_but_frames(&terminals, &mut ears, A);
    assert!(
        matches!(
            &said[..],
            [Said::Out(Out::Fact(Fact::Title(title))), Said::Out(Out::Freed)] if title == "named"
        ),
        "the live one: {said:?}"
    );
    assert_eq!(
        said_but_frames(&terminals, &mut ears, B),
        [Said::Out(Out::Freed)],
        "the exited one"
    );
    assert!(!terminals.release(A), "A is gone");
    assert!(!terminals.release(B), "B is gone");
    assert_eq!(terminals.input(A, decks("x")), Took::NoTerminal);
    terminals.output(A, bytes("late"));
    ears.nothing_more(&terminals, A);
    // One opened after is the new life's.
    terminals.open(C, GRID, ears.pty(C)).expect("C opens");
    laid_out(&terminals, &mut ears, &[C]);
    terminals.output(C, bytes("new"));
    assert_eq!(text(&ears.frame(C).0), "new");
    assert!(terminals.release(C), "C is open");
}

#[test]
fn a_terminal_opened_after_the_layout_that_lists_it_is_shown_with_no_other_layout() {
    let (terminals, mut ears) = terminals();
    lay(&terminals, &[view(A, GRID)]);
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    assert_eq!(text(&ears.frame(A).0), "", "drawn at its opening");
    ears.nothing_more(&terminals, A);
    terminals.output(A, bytes("first"));
    assert_eq!(text(&ears.frame(A).0), "first");
    ears.nothing_more(&terminals, A);
}

/// How long the display takes to place a layout: long enough for a feeder
/// that could show by the new routes while it does to be heard first.
const PLACING: Duration = Duration::from_millis(50);

#[test]
fn a_layout_is_placed_on_the_display_before_a_frame_its_routes_show() {
    // A layout's place is heard once it is over; a Frame shown by its
    // routes before it is over would be heard while the display places.
    let (terminals, mut ears) = terminals_with(|_, said| {
        if matches!(said, Said::Placed(_)) {
            thread::sleep(PLACING);
        }
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    let listed = [view(A, GRID)];
    terminals.layout(holes(&listed), &terminals_of(&listed));
    let placed = ears.expect(PAGE);
    assert_eq!(
        placed.said,
        Said::Placed(holes(&listed)),
        "as the page sent it"
    );
    let (_, shown) = ears.frame(A);
    assert!(placed.at < shown, "placed before the Frame it routes");
}

#[test]
fn a_released_terminals_last_word_comes_after_its_backlog_and_nothing_after_it() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("last\x1b]2;named\x07"));
    terminals.release(A);
    terminals.output(A, bytes("late"));
    lay(&terminals, &[view(A, GRID)]);
    let said = ears.all_said(&terminals, A);
    assert!(
        matches!(
            &said[..],
            [
                Said::Out(Out::Fact(Fact::Title(title))),
                Said::Shown(frame),
                Said::Released,
                Said::Out(Out::Freed),
            ] if title == "named" && text(frame) == "last"
        ),
        "its backlog, its view let go, its last word, then nothing: {said:?}"
    );
}

#[test]
fn a_claimed_gesture_scrolls_its_view_then_glides_it_until_it_stops() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, lines(0..30));
    laid_out(&terminals, &mut ears, &[A]);
    // 100 points a second when it ends: fast enough to glide.
    two_rows_up(&terminals, 100);
    let (scrolled, _) = ears.frame(A);
    assert_eq!(
        text(&scrolled).lines().next(),
        Some("line 24"),
        "two rows above the screen"
    );
    assert_eq!(scrolled.glide, None);
    terminals.scroll(touch(0.0, Phase::Ended, 1110));
    let (gliding, _) = ears.frame(A);
    assert!(gliding.glide.is_some(), "the glide rides in the Frame");
    // It stops 1.13 s on, 24.35 points — four rows and 0.65 point — on.
    let (stopped, _) = ears.frame(A);
    assert_eq!(stopped.glide, None);
    assert_eq!(text(&stopped).lines().next(), Some("line 19"));
    assert!(
        (stopped.offset_px - 1.3).abs() < 0.01,
        "0.65 point into its row, in px: {}",
        stopped.offset_px
    );
    // The gesture's own timer for the glide's end is still to fire.
    ears.silent_past(A, GESTURE_END_TIMEOUT);
}

#[test]
fn a_wheels_gesture_ends_after_a_silence_and_glides_its_view() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, lines(0..30));
    laid_out(&terminals, &mut ears, &[A]);
    // Two turns of a wheel 50 ms apart: no phases, 200 points a second.
    let wheel = |ms| ScrollInput {
        precise: false,
        phase: Phase::None,
        ..touch(10.0, Phase::None, ms)
    };
    terminals.scroll(wheel(1000));
    terminals.scroll(wheel(1050));
    terminals.claim(ViewId(A.0), CssPoint { x: 1.0, y: 1.0 });
    assert_eq!(text(&ears.frame(A).0).lines().next(), Some("line 24"));
    assert_eq!(text(&ears.frame(A).0).lines().next(), Some("line 22"));
    let (gliding, _) = ears.frame(A);
    assert!(
        gliding.glide.is_some(),
        "the silence ended it, and it glides"
    );
}

#[test]
fn the_persons_input_brings_a_scrolled_view_down_and_the_decks_does_not() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        input: SHORT,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, lines(0..30));
    laid_out(&terminals, &mut ears, &[A]);
    // 33 points a second: no glide.
    two_rows_up(&terminals, 300);
    assert_eq!(text(&ears.frame(A).0).lines().next(), Some("line 24"));
    let deck = Input::Paste {
        text: "x".into(),
        submit: false,
        by: Writer::Deck,
    };
    terminals.input(A, deck);
    assert_eq!(ears.expect(A).said, wrote(b"x"), "once its program reads");
    assert_eq!(ears.expect(A).said, entered_text(), "the deck's text too");
    ears.nothing_more(&terminals, A);
    terminals.input(A, paste("y", false));
    assert_eq!(ears.expect(A).said, wrote(b"y"));
    assert_eq!(ears.expect(A).said, entered_text());
    assert_eq!(
        text(&ears.frame(A).0),
        "line 26\nline 27\nline 28\nline 29",
        "at the bottom"
    );
    ears.nothing_more(&terminals, A);
}

#[test]
fn the_wheel_sends_arrows_on_the_alternate_screen_and_a_report_under_tracking() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    for session in [A, B] {
        terminals.output(session, lines(0..30));
    }
    laid_out(&terminals, &mut ears, &[A, B]);
    terminals.output(A, bytes("\x1b[?1049h"));
    let _ = ears.frame(A);
    two_rows_up(&terminals, 300);
    assert_eq!(
        ears.expect(A).said,
        wrote(b"\x1b[A\x1b[A"),
        "no history: two lines of arrows"
    );
    terminals.scroll(touch(0.0, Phase::Ended, 1310));
    gestures_handled(&terminals, &mut ears);
    ears.nothing_more(&terminals, A);
    // Back on the main screen, the program asks for the wheel (SGR).
    terminals.output(A, bytes("\x1b[?1049l\x1b[?1000h\x1b[?1006h"));
    let _ = ears.frame(A);
    two_rows_up(&terminals, 300);
    assert_eq!(
        ears.expect(A).said,
        wrote(b"\x1b[<64;1;1M"),
        "one report, at the pointer's cell"
    );
    gestures_handled(&terminals, &mut ears);
    ears.nothing_more(&terminals, A);
}

#[test]
fn option_turns_the_wheel_five_times_as_far_for_the_view_and_the_program() {
    let option = Mods {
        alt: true,
        ..Mods::default()
    };
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    for session in [A, B] {
        terminals.output(session, lines(0..30));
    }
    laid_out(&terminals, &mut ears, &[A, B]);
    // Two rows' worth of points: ten rows with Option, 45 points a second
    // — too slow to glide.
    up(&terminals, ViewId(A.0), 10.0, option, 1000, 1100);
    assert_eq!(
        text(&ears.frame(A).0).lines().next(),
        Some("line 16"),
        "ten rows above the screen"
    );
    terminals.scroll(touch(0.0, Phase::Ended, 2100));
    gestures_handled(&terminals, &mut ears);
    ears.nothing_more(&terminals, A);
    terminals.output(A, bytes("\x1b[?1049h"));
    let _ = ears.frame(A);
    up(&terminals, ViewId(A.0), 10.0, option, 3000, 1100);
    assert_eq!(
        ears.expect(A).said,
        wrote(&b"\x1b[A".repeat(10)),
        "no history: ten lines of arrows"
    );
    gestures_handled(&terminals, &mut ears);
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_pinned_view_glides_only_where_the_screen_scrolled_it() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    for session in [A, B] {
        terminals.output(session, lines(0..30));
    }
    laid_out(&terminals, &mut ears, &[A, B]);
    two_rows_up(&terminals, 300);
    assert_eq!(text(&ears.frame(A).0).lines().next(), Some("line 24"));
    terminals.scroll(touch(0.0, Phase::Ended, 1310));
    gestures_handled(&terminals, &mut ears);
    ears.nothing_more(&terminals, A);
    // A flick fast enough to glide (100 points a second), with Shift held:
    // the screen reads none of it, so nothing scrolls and nothing glides.
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    up(&terminals, ViewId(A.0), 10.0, shift, 2000, 100);
    terminals.scroll(touch(0.0, Phase::Ended, 2110));
    gestures_handled(&terminals, &mut ears);
    ears.nothing_more(&terminals, A);
    // The program asks for the wheel; its output moves no pinned view.
    terminals.output(A, bytes("\x1b[?1000h\x1b[?1006h"));
    assert_eq!(text(&ears.frame(A).0).lines().next(), Some("line 24"));
    // The same flick goes to the program alone.
    up(&terminals, ViewId(A.0), 10.0, Mods::default(), 3000, 100);
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[<64;1;1M"));
    terminals.scroll(touch(0.0, Phase::Ended, 3110));
    gestures_handled(&terminals, &mut ears);
    ears.nothing_more(&terminals, A);
}

#[test]
fn output_before_an_opening_is_shown_at_once_and_the_update_whole() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        hold: LONG,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes(&format!("XY{OPEN}AB")));
    let (before, _) = ears.frame(A);
    assert_eq!(text(&before), "XY", "what came before the opening, alone");
    terminals.output(A, bytes(&format!("CD{CLOSE}")));
    assert_eq!(text(&ears.frame(A).0), "XYABCD", "the update whole");
    ears.nothing_more(&terminals, A);
}

#[test]
fn nothing_is_drawn_inside_an_open_update_and_a_line_it_prints_again_stays_read() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        hold: LONG,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, lines(0..30));
    laid_out(&terminals, &mut ears, &[A]);
    two_rows_up(&terminals, 100);
    let (scrolled, _) = ears.frame(A);
    assert_eq!(text(&scrolled).lines().next(), Some("line 24"));
    terminals.output(A, bytes(OPEN));
    let _ = ears.frame(A);
    // ED3 and every line printed again, the update left open: the history
    // is set aside until it closes.
    let mut reprint = bytes("\x1b[2J\x1b[H\x1b[3J");
    reprint.extend(lines(0..30));
    terminals.output(A, reprint);
    // Meanwhile a draw is asked: the display's scale changed, and the cell
    // measured at it — the same cells in points.
    let cell = CellMetrics {
        width: 2 * CELL.width,
        height: 2 * CELL.height,
    };
    terminals.metrics(cell, 2.0 * SCALE);
    terminals.output(A, bytes(CLOSE));
    let (shown, _) = ears.frame(A);
    assert_eq!(
        text(&shown).lines().next(),
        Some("line 24"),
        "the update shown whole, the line read kept"
    );
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_copy_inside_an_open_update_waits_for_it_to_be_shown() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        hold: LONG,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes(&format!("XY{OPEN}AB")));
    let _ = ears.frame(A);
    let (done, copied) = mpsc::channel();
    terminals.copy(A, move |answer| {
        let _ = done.send(answer);
    });
    terminals.output(A, bytes(&format!("CD{CLOSE}")));
    assert_eq!(
        copied.recv_timeout(WAIT),
        Ok(Copied::Text { lines: 1, bytes: 6 }),
        "the update whole"
    );
    assert_eq!(ears.pasteboard.texts(), ["XYABCD"]);
    assert_eq!(text(&ears.frame(A).0), "XYABCD");
    ears.nothing_more(&terminals, A);
}

/// An update the program never closes is shown at its timeout, by the
/// terminals' own timer. That the timeout counts from the last opening and
/// ends the update, the feeder's test holds with the timer in hand: here a
/// second opening would have to come before the first one's timeout, which
/// only the scheduler decides.
#[test]
fn an_update_left_open_is_shown_at_its_timeout() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        hold: SHORT,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    let sent = Instant::now();
    terminals.output(A, bytes(&format!("{OPEN}A")));
    assert_eq!(text(&ears.frame(A).0), "", "what stood before the opening");
    let (shown, at) = ears.frame(A);
    assert_eq!(text(&shown), "A", "the update, at its timeout");
    assert!(at >= sent + SHORT, "held {:?}", at - sent);
    ears.silent_past(A, SHORT);
}

/// Three sizes a view takes one after another, none [`GRID`].
const SIZES: [Grid; 3] = [
    Grid { cols: 30, rows: 6 },
    Grid { cols: 25, rows: 8 },
    Grid { cols: 40, rows: 10 },
];

#[test]
fn a_view_is_drawn_at_once_at_each_size_the_screen_as_it_stands() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        settle: LONG,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    for grid in SIZES {
        lay(&terminals, &[view(A, grid)]);
        let (frame, _) = ears.frame(A);
        assert_eq!(
            frame.rows.len(),
            usize::from(GRID.rows),
            "the screen as it stands"
        );
    }
    ears.nothing_more(&terminals, A);
}

/// The wait here is long enough that the three sizes come within it.
#[test]
fn the_screen_and_the_pty_take_the_last_size_after_quiet() {
    let settle = Duration::from_millis(300);
    let (terminals, mut ears) = terminals_waiting(Waits { settle, ..WAITS });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    let mut last = Instant::now();
    for grid in SIZES {
        last = Instant::now();
        lay(&terminals, &[view(A, grid)]);
    }
    for _ in SIZES {
        let _ = ears.frame(A);
    }
    let heard = ears.expect(A);
    assert_eq!(heard.said, Said::Sized(SIZES[2]), "only the last size");
    assert!(
        heard.at >= last + settle,
        "after {:?} of quiet",
        heard.at - last
    );
    let (frame, _) = ears.frame(A);
    assert_eq!(
        frame.rows.len(),
        usize::from(SIZES[2].rows),
        "the screen took it"
    );
    assert_eq!(frame.rows[0].cells.len(), usize::from(SIZES[2].cols));
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_tile_s_view_sizes_its_terminal_by_its_form_at_the_stage_s_area_not_by_its_box() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        settle: SHORT,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    // Its box, as the page measured it, a column short of the form's
    // count: the whole stage's area, which holds `grid`.
    let grid = Grid { cols: 30, rows: 6 };
    let boxed = view(
        A,
        Grid {
            cols: grid.cols - 1,
            ..grid
        },
    );
    let whole = view(A, grid).rect();
    let tile = ViewTerminal {
        form: Some(HoleForm {
            width_of: 1.0,
            width_px: 0.0,
            height_of: 1.0,
            height_px: 0.0,
        }),
        ..boxed.terminal
    };
    let layout = Layout {
        stage: Some(StageArea {
            width: whole.width,
            height: whole.height,
        }),
        ..holes(&[boxed])
    };
    terminals.layout(layout, &[tile]);
    let _ = ears.frame(A);
    assert_eq!(ears.expect(A).said, Said::Sized(grid), "its form's");
    let (frame, _) = ears.frame(A);
    assert_eq!(frame.rows[0].cells.len(), usize::from(grid.cols));
    ears.silent_past(A, SHORT);
}

#[test]
fn a_row_the_program_fills_while_a_size_waits_wraps_nothing_into_the_next() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        settle: LONG,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    // A full-screen program: the alternate screen is cut to a new width,
    // never laid out anew.
    terminals.output(A, bytes("\x1b[?1049h"));
    let _ = ears.frame(A);
    // The view narrows by two columns and comes back before quiet. The
    // program hears neither, and fills a row at the width it knows.
    let narrow = Grid {
        cols: GRID.cols - 2,
        ..GRID
    };
    lay(&terminals, &[view(A, narrow)]);
    let _ = ears.frame(A);
    let row = "0123456789".repeat(2);
    terminals.output(A, bytes(&format!("\x1b[3;1H{row}")));
    let _ = ears.frame(A);
    lay(&terminals, &[view(A, GRID)]);
    let (frame, _) = ears.frame(A);
    assert_eq!(
        text(&frame),
        format!("\n\n{row}"),
        "the row whole, nothing wrapped into the next"
    );
    // Its screen never stood at a size it did not hear: nothing to tell.
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_frozen_size_reaches_no_pty_and_the_lift_brings_the_last_one_after_quiet() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        settle: SHORT,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.freeze(FreezeBy::Window, true);
    for grid in SIZES {
        lay(&terminals, &[view(A, grid)]);
        let (frame, _) = ears.frame(A);
        assert_eq!(
            frame.rows.len(),
            usize::from(GRID.rows),
            "the screen as it stands"
        );
    }
    // The last stands past the wait: unfrozen, it would reach the PTY.
    ears.silent_past(A, SHORT);
    let lifted = Instant::now();
    terminals.freeze(FreezeBy::Window, false);
    let heard = ears.expect(A);
    assert_eq!(heard.said, Said::Sized(SIZES[2]), "only the last size");
    assert!(
        heard.at >= lifted + SHORT,
        "after quiet from the lift, not {:?}",
        heard.at - lifted
    );
    let (frame, _) = ears.frame(A);
    assert_eq!(
        frame.rows.len(),
        usize::from(SIZES[2].rows),
        "the screen took it"
    );
    ears.silent_past(A, SHORT);
}

#[test]
fn a_layout_a_gesture_holds_sizes_no_pty_and_the_one_that_lets_go_sizes_each_once_after_quiet() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        settle: SHORT,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    let lay_held = |listed: &[Hole], held: bool| {
        let layout = Layout {
            held,
            ..holes(listed)
        };
        terminals.layout(layout, &terminals_of(listed));
    };
    lay_held(&[view(A, Grid { cols: 30, rows: 6 })], true);
    let (frame, _) = ears.frame(A);
    assert_eq!(
        frame.rows.len(),
        usize::from(GRID.rows),
        "the screen as it stands"
    );
    // A terminal opened while the gesture holds holds too.
    let b = Grid { cols: 24, rows: 7 };
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    lay_held(&[view(A, Grid { cols: 25, rows: 8 }), view(B, b)], true);
    let _ = ears.frame(A);
    let _ = ears.frame(B);
    // Both sizes stand past the wait: unheld, each would reach its PTY.
    ears.silent_past(A, SHORT);
    ears.nothing_more(&terminals, B);
    let last = Grid { cols: 40, rows: 10 };
    let lifted = Instant::now();
    // A drawn at its new size at once; B, laid out as it was, not.
    lay_held(&[view(A, last), view(B, b)], false);
    let _ = ears.frame(A);
    for (session, grid) in [(A, last), (B, b)] {
        let heard = ears.expect(session);
        assert_eq!(heard.said, Said::Sized(grid), "only the last size");
        assert!(
            heard.at >= lifted + SHORT,
            "after quiet from the lift, not {:?}",
            heard.at - lifted
        );
        let (frame, _) = ears.frame(session);
        assert_eq!(frame.rows.len(), usize::from(grid.rows), "took it");
    }
    ears.silent_past(A, SHORT);
    ears.nothing_more(&terminals, B);
}

#[test]
fn a_terminal_opened_while_the_size_is_frozen_holds_too() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        settle: SHORT,
        ..WAITS
    });
    terminals.freeze(FreezeBy::Window, true);
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    let grid = Grid { cols: 30, rows: 6 };
    lay(&terminals, &[view(A, grid)]);
    let (frame, _) = ears.frame(A);
    assert_eq!(
        frame.rows.len(),
        usize::from(GRID.rows),
        "the size it opened at"
    );
    ears.silent_past(A, SHORT);
    terminals.freeze(FreezeBy::Window, false);
    assert_eq!(ears.expect(A).said, Said::Sized(grid));
    let (frame, _) = ears.frame(A);
    assert_eq!(
        frame.rows.len(),
        usize::from(grid.rows),
        "the screen took it"
    );
    ears.silent_past(A, SHORT);
}

#[test]
fn the_history_limit_reaches_every_screen_open_and_opened_after() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.set_history_limit(2);
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    laid_out(&terminals, &mut ears, &[A, B]);
    let tall = Grid {
        cols: GRID.cols,
        rows: 3 * GRID.rows,
    };
    for session in [A, B] {
        terminals.output(session, lines(0..20));
        let _ = ears.frame(session);
    }
    // Grown, the screen takes back the lines its history kept.
    lay(&terminals, &[view(A, tall), view(B, tall)]);
    for session in [A, B] {
        let shown = text(&ears.frame(session).0);
        assert_eq!(
            shown.lines().next(),
            Some("line 14"),
            "two lines of history, no more: {shown:?}"
        );
    }
}

#[test]
fn a_backlog_of_output_holds_no_timer_back() {
    // Hold the first layout until both pieces are queued. While the feeder
    // handles the first bytes, let the resize timer come due. The next
    // piece must wait for the resize, however long the thread was asleep.
    let (queued, backlog) = mpsc::channel();
    let backlog = Mutex::new(Some(backlog));
    let waits = Waits {
        settle: SHORT,
        ..WAITS
    };
    let (terminals, mut ears) = terminals_of_waits(waits, BLINK, move |_, said| match said {
        Said::Shown(_) => {
            if let Some(backlog) = lock(&backlog).take() {
                backlog.recv_timeout(WAIT).expect("both pieces queued");
            }
        }
        Said::Out(Out::Launched) => thread::sleep(SHORT),
        _ => {}
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    let grid = Grid { cols: 30, rows: 6 };
    let resized = Instant::now();
    lay(&terminals, &[view(A, grid)]);
    terminals.output(A, bytes("x"));
    // The second piece asks for a reply, so the PTY observes both events.
    terminals.output(A, bytes("\x1b[c"));
    queued.send(()).expect("the feeder waits for its backlog");

    let mut next_pty = || loop {
        let heard = ears.expect(A);
        if !matches!(heard.said, Said::Shown(_)) {
            break heard;
        }
    };
    let heard = next_pty();
    assert_eq!(heard.said, Said::Sized(grid), "before the second piece");
    assert!(heard.at >= resized + SHORT, "after the wait");
    assert_eq!(next_pty().said, wrote(DA1), "the queued query answered");
}

#[test]
fn a_panic_takes_down_one_terminal_and_the_others_go_on() {
    let armed = Arc::new(AtomicBool::new(false));
    let fails = Arc::clone(&armed);
    let (terminals, mut ears) = terminals_with(move |session, said| {
        if session == A && matches!(said, Said::Shown(_)) && fails.swap(false, Ordering::SeqCst) {
            panic!("the display fails");
        }
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    laid_out(&terminals, &mut ears, &[A, B]);
    armed.store(true, Ordering::SeqCst);
    terminals.output(A, bytes("alpha"));
    assert_eq!(ears.expect(A).said, Said::Out(Out::Fell));
    terminals.output(A, bytes("more\x1b[c"));
    terminals.output(B, bytes("beta"));
    assert_eq!(text(&ears.frame(B).0), "beta", "the others go on");
    // The fallen one's program still hears its size, and nothing else
    // comes from it: no Frame, no answer, no input written, no second fall.
    terminals.input(A, paste("ls", true));
    let grid = Grid { cols: 30, rows: 6 };
    lay(&terminals, &[view(A, grid), view(B, GRID)]);
    assert_eq!(ears.expect(A).said, Said::Sized(grid));
    assert!(running_comes_to(&terminals, 2), "both feeders run");
    // A release still frees it and lets its view go: its feeder ends, and
    // B's goes on.
    terminals.release(A);
    assert_eq!(ears.expect(A).said, Said::Released);
    assert_eq!(ears.expect(A).said, Said::Out(Out::Freed));
    assert!(
        running_comes_to(&terminals, 1),
        "the fallen one's feeder ends"
    );
    terminals.output(B, bytes(" gamma"));
    assert_eq!(text(&ears.frame(B).0), "beta gamma");
    ears.nothing_more(&terminals, A);
}

#[test]
fn an_exited_terminal_still_shows_and_a_released_one_shows_nothing() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        settle: LONG,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("done"));
    assert_eq!(text(&ears.frame(A).0), "done");
    terminals.exited(A);
    let grid = Grid { cols: 30, rows: 6 };
    lay(&terminals, &[view(A, grid)]);
    assert_eq!(text(&ears.frame(A).0), "done", "its view drawn at once");
    let (frame, _) = ears.frame(A);
    assert_eq!(
        frame.rows.len(),
        usize::from(grid.rows),
        "it still shows, and waits for no quiet: no PTY to tell"
    );
    assert_eq!(text(&frame), "done");
    terminals.release(A);
    assert_eq!(ears.expect(A).said, Said::Released, "its view let go");
    assert_eq!(ears.expect(A).said, Said::Out(Out::Freed), "its last word");
    terminals.output(A, bytes("late"));
    lay(&terminals, &[view(A, GRID)]);
    ears.nothing_more(&terminals, A);
}

#[test]
fn closing_ends_a_feeder_before_its_backlog() {
    let (terminals, mut ears) = terminals_with_a_slow();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    // A backlog that takes the feeder a second to read.
    for _ in 0..Duration::from_secs(1).as_millis() / SLOW.as_millis() {
        terminals.output(A, bytes("x"));
    }
    let closing = Instant::now();
    drop(terminals);
    assert!(
        closing.elapsed() < QUIET,
        "closed in {:?}",
        closing.elapsed()
    );
}

#[test]
fn closing_waits_for_a_feeder_released_before() {
    let (terminals, mut ears) = terminals_with_a_slow();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    for _ in 0..Duration::from_secs(1).as_millis() / SLOW.as_millis() {
        terminals.output(A, bytes("x"));
    }
    terminals.release(A);
    drop(terminals);
    // What came before the close; then no feeder holds the outlet, its PTY
    // or the display, and the test lets go of its own.
    let Ears { heard, line, .. } = ears;
    drop(line);
    while heard.try_recv().is_ok() {}
    assert_eq!(
        heard.try_recv().err(),
        Some(TryRecvError::Disconnected),
        "nothing is handed out after the close"
    );
}

#[test]
fn a_query_is_answered_right_after_its_piece_and_inside_an_update_at_once() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        hold: LONG,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("ab\x1b[cd"));
    assert_eq!(
        ears.expect(A).said,
        wrote(DA1),
        "the answer, after its piece"
    );
    assert_eq!(text(&ears.frame(A).0), "abd");
    terminals.output(A, bytes(&format!("{OPEN}\x1b[c")));
    assert_eq!(
        text(&ears.frame(A).0),
        "abd",
        "what stood before the opening"
    );
    assert_eq!(
        ears.expect(A).said,
        wrote(DA1),
        "an open update holds the Frame, not the answer"
    );
}

#[test]
fn answers_and_input_reach_the_pty_in_the_order_they_arose() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("\x1b[c"));
    terminals.input(A, paste("ls", true));
    terminals.input(A, paste("pwd", false));
    assert_eq!(ears.expect(A).said, wrote(DA1));
    let _ = ears.frame(A);
    assert_eq!(ears.expect(A).said, wrote(b"ls"), "the paste");
    assert_eq!(ears.expect(A).said, wrote(b"\r"), "Enter, on its own");
    assert_eq!(ears.expect(A).said, entered_text());
    assert_eq!(ears.expect(A).said, wrote(b"pwd"), "the next input after");
    assert_eq!(ears.expect(A).said, entered_text());
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_paste_is_bracketed_once_the_program_set_bracketed_paste() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.input(A, paste("a\nb", false));
    assert_eq!(ears.expect(A).said, wrote(b"a\rb"));
    assert_eq!(ears.expect(A).said, entered_text());
    terminals.output(A, bytes("\x1b[?2004h"));
    terminals.input(A, paste("a\nb", false));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[200~a\rb\x1b[201~"));
    assert_eq!(ears.expect(A).said, entered_text());
    ears.nothing_more(&terminals, A);
}

#[test]
fn what_the_program_reports_is_handed_out_as_read_and_a_title_only_when_new() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    let titles: String = (0..1000).map(|n| format!("\x1b]2;{n}\x07")).collect();
    terminals.output(A, bytes(&format!("\x1b]7;file:///tmp\x07{titles}x")));
    assert_eq!(
        ears.expect(A).said,
        Said::Out(Out::Fact(Fact::Cwd("file:///tmp".to_string())))
    );
    assert_eq!(
        ears.expect(A).said,
        Said::Out(Out::Fact(Fact::Title("999".to_string()))),
        "of a piece's titles, the last"
    );
    assert_eq!(text(&ears.frame(A).0), "x");
    terminals.output(A, bytes("\x1b]2;999\x07y"));
    assert_eq!(text(&ears.frame(A).0), "xy", "the same title: nothing");
    ears.nothing_more(&terminals, A);
}

#[test]
fn what_the_program_writes_for_the_clipboard_goes_there_and_not_out() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    // "copied", a read, bytes not UTF-8 and no bytes, then "again" — in
    // base64.
    let requests = "\x1b]52;c;Y29waWVk\x07\x1b]52;c;?\x07\x1b]52;c;//4=\x07\x1b]52;c;\x07\x1b]52;c;YWdhaW4=\x07";
    terminals.output(A, bytes(&format!("{requests}x")));
    assert_eq!(text(&ears.frame(A).0), "x", "nothing else handed out");
    assert_eq!(
        ears.pasteboard.texts(),
        ["copied", "again"],
        "only the writes of some UTF-8, in order"
    );
    ears.nothing_more(&terminals, A);
}

/// A copy of `session`'s buffer asked for: where its answer comes.
fn ask_copy(terminals: &Terminals, session: SessionId) -> Receiver<Copied> {
    let (done, copied) = mpsc::channel();
    terminals.copy(session, move |answer| {
        let _ = done.send(answer);
    });
    copied
}

/// What a copy of `session`'s buffer answers.
fn copy(terminals: &Terminals, session: SessionId) -> Copied {
    let copied = ask_copy(terminals, session);
    copied.recv_timeout(WAIT).expect("the copy answers")
}

#[test]
fn a_copy_puts_the_whole_shown_buffer_on_the_clipboard_and_tells_its_size() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    assert_eq!(copy(&terminals, B), Copied::Nothing, "no text");
    terminals.output(A, lines(0..30));
    terminals.output(A, bytes("tail \t "));
    let whole: String = (0..30).map(|n| format!("line {n}\n")).collect::<String>() + "tail";
    assert_eq!(
        copy(&terminals, A),
        Copied::Text {
            lines: 31,
            bytes: whole.len() as u32,
        },
        "the history and the screen, after the output before it"
    );
    terminals.output(A, bytes("\x1b[?1049h\x1b[Halt"));
    assert_eq!(
        copy(&terminals, A),
        Copied::Text { lines: 1, bytes: 3 },
        "the alternate screen alone"
    );
    assert_eq!(ears.pasteboard.texts(), [whole, "alt".to_string()]);
    assert_eq!(
        copy(&terminals, SessionId(9)),
        Copied::Nothing,
        "no terminal"
    );
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_release_answers_whether_a_terminal_was_open() {
    let (terminals, ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    assert!(terminals.release(A), "A was open");
    assert!(!terminals.release(A), "A is released already");
    assert!(!terminals.release(B), "B never opened");
}

/// Terminals that hold the first thing A says that `at` picks — a Frame
/// on the display, bytes to its PTY — until the gate opens (or twice
/// [`WAIT`] passes, so it outlasts what a test waits for meanwhile): A's
/// feeder reads nothing until then. The gate, the terminals, and what they
/// hand out.
fn terminals_with_a_gate(at: fn(&Said) -> bool) -> (Sender<()>, Terminals, Ears) {
    let (open, first) = gate_at(at);
    let (terminals, ears) = terminals_with(first);
    (open, terminals, ears)
}

/// The gate of [`terminals_with_a_gate`], and what holds A at it, to run on
/// each thing said.
fn gate_at(
    at: fn(&Said) -> bool,
) -> (
    Sender<()>,
    impl Fn(SessionId, &Said) + Send + Sync + 'static,
) {
    let (open, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(Some(gate));
    let first = move |session: SessionId, said: &Said| {
        if session == A && at(said) {
            let first = lock(&gate).take();
            if let Some(gate) = first {
                let _ = gate.recv_timeout(2 * WAIT);
            }
        }
    };
    (open, first)
}

/// A copy's turn is the one it was asked at, however late its terminal comes
/// to it: B's, asked for after A's and done before it, stays.
#[test]
fn a_copy_its_terminal_comes_to_late_takes_no_place_of_a_later_one_of_another() {
    let (open, terminals, ears) = terminals_with_a_gate(|said| matches!(said, Said::Wrote(_)));
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    // A is held writing its answer to a query, its copy behind that.
    terminals.output(A, bytes("a\x1b[c"));
    let late = ask_copy(&terminals, A);
    terminals.output(B, bytes("b"));
    assert_eq!(
        copy(&terminals, B),
        Copied::Text { lines: 1, bytes: 1 },
        "asked for last"
    );
    open.send(()).expect("the gate");
    assert_eq!(late.recv_timeout(WAIT), Ok(Copied::Nothing), "asked for before");
    assert_eq!(ears.pasteboard.texts(), ["b"]);
}

/// The texts one piece of output writes share its turn and all land, in
/// order; one split between two pieces has the second's, so it is later than
/// a copy asked for between them. An open update holds that copy until the
/// text is written.
#[test]
fn a_program_s_texts_land_in_order_and_one_split_around_a_copy_is_the_later() {
    let (open, terminals, ears) = terminals_with_a_gate(|said| matches!(said, Said::Wrote(_)));
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    // "x", "y" and "z" in base64. A is held at its answer to the query until
    // all of it is queued.
    let texts = "\x1b]52;c;eA==\x07\x1b]52;c;eQ==\x07";
    terminals.output(A, bytes(&format!("a{texts}\x1b[c{OPEN}\x1b]52;c;e")));
    let between = ask_copy(&terminals, A);
    terminals.output(A, bytes(&format!("g==\x07{CLOSE}")));
    open.send(()).expect("the gate");
    assert_eq!(between.recv_timeout(WAIT), Ok(Copied::Nothing), "z is later");
    assert_eq!(ears.pasteboard.texts(), ["x", "y", "z"]);
}

/// A's output in flight brought to the bound while its feeder is held at
/// the gate, drawing its view as first laid out: a piece, and the bound's
/// worth after it.
fn a_held_at_the_bound() -> (Sender<()>, Arc<Terminals>, Ears) {
    let (open, terminals, ears) = terminals_with_a_gate(|said| matches!(said, Said::Shown(_)));
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    lay(&terminals, &[view(A, GRID)]);
    terminals.output(A, bytes("x"));
    terminals.output(A, vec![b'y'; OUTPUT_IN_FLIGHT]);
    (open, Arc::new(terminals), ears)
}

/// `output` on a thread of its own — left behind if it never returns, so a
/// broken bound fails the test rather than hangs it: the word it sends
/// when it returns.
fn output_aside(terminals: &Arc<Terminals>, text: &'static str) -> Receiver<()> {
    let terminals = Arc::clone(terminals);
    let (done, returned) = mpsc::channel();
    thread::spawn(move || {
        terminals.output(A, bytes(text));
        let _ = done.send(());
    });
    returned
}

#[test]
fn output_waits_while_the_bound_is_unread_and_goes_on_as_the_feeder_reads() {
    let (open, terminals, mut ears) = a_held_at_the_bound();
    let returned = output_aside(&terminals, "z");
    assert_eq!(
        returned.recv_timeout(QUIET),
        Err(RecvTimeoutError::Timeout),
        "it waits while the bound is unread"
    );
    open.send(()).expect("the gate");
    assert_eq!(
        returned.recv_timeout(WAIT),
        Ok(()),
        "it goes on once the feeder reads"
    );
    assert_eq!(text(&ears.frame(A).0), "", "as first laid out");
    assert_eq!(text(&ears.frame(A).0), "x");
    let _ = ears.frame(A);
    let shown = text(&ears.frame(A).0);
    assert!(shown.ends_with("yyyyz"), "nothing lost: {shown:?}");
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_release_lets_a_waiting_output_go_without_its_feeder() {
    let (open, terminals, mut ears) = a_held_at_the_bound();
    let returned = output_aside(&terminals, "z");
    assert_eq!(
        returned.recv_timeout(QUIET),
        Err(RecvTimeoutError::Timeout),
        "it waits while the bound is unread"
    );
    assert!(terminals.release(A));
    assert_eq!(
        returned.recv_timeout(WAIT),
        Ok(()),
        "the release lets it go, the feeder still held"
    );
    let start = Instant::now();
    terminals.output(A, vec![b'w'; 2 * OUTPUT_IN_FLIGHT]);
    assert!(start.elapsed() < QUIET, "a released session never waits");
    open.send(()).expect("the gate");
    // What came before the release is still read and shown, then its view
    // is let go; nothing after it.
    assert_eq!(text(&ears.frame(A).0), "", "as first laid out");
    assert_eq!(text(&ears.frame(A).0), "x");
    assert!(text(&ears.frame(A).0).ends_with("yyyy"));
    assert_eq!(ears.expect(A).said, Said::Released);
    assert_eq!(ears.expect(A).said, Said::Out(Out::Freed));
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_page_life_s_end_lets_a_waiting_output_go_without_its_feeder() {
    // A shows in no view: its feeder is held writing its answer to a query,
    // outside the display's lock the end takes.
    let (open, terminals, mut ears) = terminals_with_a_gate(|said| matches!(said, Said::Wrote(_)));
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, bytes("\x1b[c"));
    terminals.output(A, vec![b'y'; OUTPUT_IN_FLIGHT]);
    let terminals = Arc::new(terminals);
    let returned = output_aside(&terminals, "z");
    assert_eq!(
        returned.recv_timeout(QUIET),
        Err(RecvTimeoutError::Timeout),
        "it waits while the bound is unread"
    );
    terminals.page_gone();
    assert_eq!(
        returned.recv_timeout(WAIT),
        Ok(()),
        "the end lets it go, the feeder still held"
    );
    open.send(()).expect("the gate");
    assert_eq!(ears.expect(A).said, wrote(DA1), "what came before is read");
    assert_eq!(ears.expect(A).said, Said::Out(Out::Freed));
    ears.nothing_more(&terminals, A);
}

/// A released as this goes, however the test ends: an output that still waits
/// returns then, and its thread ends.
struct ReleasesA<'a>(&'a Terminals);

impl Drop for ReleasesA<'_> {
    fn drop(&mut self) {
        self.0.release(A);
    }
}

/// The bytes counted in flight.
fn unread(credit: &Credit) -> usize {
    lock(&credit.flight).unread
}

/// A whose output the history's window holds back ([`held_by_the_window`]).
struct HeldByTheWindow {
    terminals: Terminals,
    ears: Ears,
    /// A's own.
    credit: Arc<Credit>,
    /// Every slot of the budget, another terminal's.
    _held: Vec<Reserved>,
    /// Outlives the terminals. Taken apart, it is bound first, as bindings
    /// are dropped from the last to the first.
    _dir: TemporaryDir,
}

/// The history's window holds A's output back: all of it is read, and it
/// stays counted in flight, as much as may be. No body of A's is packed or
/// written, as another terminal has every slot of the budget. `first` runs on
/// each thing handed out, as in [`terminals_with`].
fn held_by_the_window(first: impl Fn(SessionId, &Said) + Send + Sync + 'static) -> HeldByTheWindow {
    let dir = TemporaryDir::new();
    let (terminals, mut ears) = terminals_in(2_000_000, Some(dir.0.clone()), first);
    let packer = &terminals.common.packer;
    let other = PackingSender {
        session: B,
        generation: 0,
    };
    packer.register(other, |_| true);
    let held = std::iter::from_fn(|| packer.reserve(other, Kind::Packing, 1, Priority::Background))
        .collect();
    packer.withdraw(other, Kind::Packing);

    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    // The deck's input is written once its wait from the open is over: that
    // timer, let run on, would wake the feeder in place of the hold's.
    terminals.input(A, decks("ready"));
    assert_eq!(ears.expect(A).said, wrote(b"ready"));
    assert_eq!(ears.expect(A).said, entered_text());
    let credit = Arc::clone(&lock(&terminals.table).feeders[&A].credit);
    // As much as may be in flight, until the window, looking at the history
    // between two pieces, holds the next one back.
    let piece = [vec![b'y'; 2_046], bytes("\r\n")].concat().repeat(128);
    assert_eq!(piece.len(), OUTPUT_IN_FLIGHT);
    let holds = (0..MOST_BEYOND_WINDOW_BYTES / piece.len() as u64).any(|_| {
        terminals.output(A, piece.clone());
        // The key is written once the piece is read and done with.
        terminals.input(A, key(A, PressKey::Down));
        assert_eq!(ears.expect(A).said, wrote(b"\x1b[B"));
        let entered = Out::Entered(Entry::Key { navigation: true });
        assert_eq!(ears.expect(A).said, Said::Out(entered));
        unread(&credit) >= OUTPUT_IN_FLIGHT
    });
    assert!(holds, "all is read, and the window keeps it in flight");
    HeldByTheWindow {
        terminals,
        ears,
        credit,
        _held: held,
        _dir: dir,
    }
}

/// A query sent to A on a thread of `scope`, waiting for room in `credit` by
/// now: the word it sends when it returns.
fn query_waiting<'scope>(
    scope: &'scope thread::Scope<'scope, '_>,
    terminals: &'scope Terminals,
    credit: &Arc<Credit>,
) -> Receiver<()> {
    let (done, returned) = mpsc::channel();
    let outside = Arc::strong_count(credit);
    scope.spawn(move || {
        terminals.output(A, bytes("\x1b[c"));
        let _ = done.send(());
    });
    // An output has the credit of its own from when it comes for room until
    // it returns.
    let end = Instant::now() + WAIT;
    while Arc::strong_count(credit) == outside {
        assert!(Instant::now() < end, "the output comes for room");
        thread::yield_now();
    }
    assert!(unread(credit) >= OUTPUT_IN_FLIGHT, "there is none yet");
    assert_eq!(returned.try_recv(), Err(TryRecvError::Empty), "it waits");
    returned
}

/// An output that waits for the room the window keeps goes on once the hold's
/// time passes on A's own feeder, which hears nothing meanwhile: no output,
/// no input, and no body packed or written.
#[test]
fn an_output_the_window_holds_back_goes_on_by_the_holds_time_alone() {
    let HeldByTheWindow {
        _dir,
        terminals,
        mut ears,
        credit,
        _held,
    } = held_by_the_window(|_, _| ());
    thread::scope(|scope| {
        let _releases = ReleasesA(&terminals);
        let returned = query_waiting(scope, &terminals, &credit);
        assert_eq!(
            returned.recv_timeout(HOLD_WAIT + WAIT),
            Ok(()),
            "it goes on once the hold's time passes"
        );
        // Its query is answered; the page may hear of history cut before.
        while ears.expect(A).said != wrote(DA1) {}
    });
}

/// An output that waits for the room the window keeps returns at A's release,
/// its bytes dropped. The release alone lets it go: A's feeder is held
/// writing a key from before it to after the output is back, so no timer of
/// its passes and no write of its is heard of.
#[test]
fn a_release_lets_an_output_the_window_holds_back_go_with_its_bytes_dropped() {
    const UP: &[u8] = b"\x1b[A";
    let (open, first) = gate_at(|said| *said == wrote(UP));
    let HeldByTheWindow {
        _dir,
        terminals,
        mut ears,
        credit,
        _held,
    } = held_by_the_window(first);
    terminals.input(A, key(A, PressKey::Up));
    thread::scope(|scope| {
        let _releases = ReleasesA(&terminals);
        let returned = query_waiting(scope, &terminals, &credit);
        assert!(terminals.release(A));
        assert_eq!(
            returned.recv_timeout(WAIT),
            Ok(()),
            "the release lets it go"
        );
    });
    let back = Instant::now();
    assert!(unread(&credit) >= OUTPUT_IN_FLIGHT, "no room made");
    open.send(()).expect("the gate");
    let up = ears.expect(A);
    assert_eq!(up.said, wrote(UP));
    assert!(up.at >= back, "the feeder was held until it was back");
    // The feeder ends, and answers no query on the way.
    loop {
        let said = ears.expect(A).said;
        assert_ne!(said, wrote(DA1), "its bytes are dropped");
        if said == Said::Out(Out::Freed) {
            break;
        }
    }
}

#[test]
fn a_terminal_says_it_is_launched_once_at_its_programs_first_bytes() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("\x1b[cx"));
    assert_eq!(ears.expect(A).said, wrote(DA1));
    assert_eq!(text(&ears.frame(A).0), "x");
    terminals.output(A, bytes("y"));
    assert_eq!(text(&ears.frame(A).0), "xy");
    ears.nothing_more(&terminals, A);
    ears.nothing_more(&terminals, B);
    assert_eq!(ears.launched, [A], "once, and not B, which said nothing");
}

/// A key pressed in `session`'s view with nothing held.
fn key(session: SessionId, key: PressKey) -> Input {
    Input::Key {
        view: ViewId(session.0),
        press: Press {
            key,
            code: None,
            value: None,
            char: None,
            text: None,
            shift: false,
            alt: false,
            ctrl: false,
            meta: false,
        },
    }
}

/// The deck typing `text`.
fn decks(text: &str) -> Input {
    Input::Text {
        text: text.into(),
        submit: false,
        by: Writer::Deck,
        view: None,
    }
}

#[test]
fn the_persons_input_goes_at_once_while_the_decks_waits_for_the_program() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        input: LONG,
        ..WAITS
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    assert_eq!(
        terminals.input(A, decks("one")),
        Took::Taken,
        "kept is taken"
    );
    terminals.input(A, key(A, PressKey::Down));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[B"), "the person's");
    assert_eq!(
        ears.expect(A).said,
        Said::Out(Out::Entered(Entry::Key { navigation: true }))
    );
    ears.nothing_more(&terminals, A);
    assert_eq!(terminals.input(B, decks("x")), Took::NoTerminal);
}

#[test]
fn the_decks_input_goes_in_order_once_its_wait_from_the_open_is_over() {
    let (terminals, mut ears) = terminals_waiting(Waits {
        input: SHORT,
        ..WAITS
    });
    let opened = Instant::now();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.input(A, decks("one"));
    terminals.input(A, decks("two"));
    let one = ears.expect(A);
    assert_eq!(one.said, wrote(b"one"));
    assert!(one.at >= opened + SHORT, "once its program reads");
    assert_eq!(ears.expect(A).said, entered_text());
    assert_eq!(ears.expect(A).said, wrote(b"two"), "in order");
    assert_eq!(ears.expect(A).said, entered_text());
    terminals.input(A, decks("three"));
    assert_eq!(ears.expect(A).said, wrote(b"three"), "no wait any more");
    assert_eq!(ears.expect(A).said, entered_text());
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_key_that_sends_nothing_is_no_input_and_leaves_a_scrolled_view() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, lines(0..30));
    laid_out(&terminals, &mut ears, &[A]);
    two_rows_up(&terminals, 300);
    assert_eq!(text(&ears.frame(A).0).lines().next(), Some("line 24"));
    let Input::Key { view, mut press } = key(A, PressKey::Char) else {
        unreachable!()
    };
    press.meta = true;
    terminals.input(A, Input::Key { view, press });
    ears.nothing_more(&terminals, A);
}

#[test]
fn shift_page_up_pages_the_view_it_was_pressed_in_and_sends_nothing() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, lines(0..30));
    laid_out(&terminals, &mut ears, &[A]);
    let Input::Key { view, mut press } = key(A, PressKey::PageUp) else {
        unreachable!()
    };
    press.shift = true;
    terminals.input(A, Input::Key { view, press });
    assert_eq!(
        text(&ears.frame(A).0),
        "line 22\nline 23\nline 24\nline 25\nline 26",
        "four rows up: the view's rows less one"
    );
    ears.nothing_more(&terminals, A);
}

#[test]
fn what_the_person_writes_through_a_view_without_input_reaches_nothing_but_its_page_keys_page() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, lines(0..30));
    let without = view(A, GRID).input(false);
    lay(&terminals, &[without]);
    let _ = ears.frame(A);
    ears.pasteboard.holds(Some("ls"), None);
    let through = Some(without.terminal.view);
    terminals.input(A, key(A, PressKey::Down));
    terminals.input(
        A,
        Input::Text {
            text: "x".into(),
            submit: true,
            by: Writer::Person,
            view: through,
        },
    );
    terminals.input(A, Input::Pasteboard { view: through });
    ears.nothing_more(&terminals, A);
    let Input::Key { view, mut press } = key(A, PressKey::PageUp) else {
        unreachable!()
    };
    press.shift = true;
    terminals.input(A, Input::Key { view, press });
    assert_eq!(
        text(&ears.frame(A).0),
        "line 22\nline 23\nline 24\nline 25\nline 26",
        "its page keys page it"
    );
    // A view no layout listed yet: written, as before the layout said.
    let Input::Key { press, .. } = key(A, PressKey::Down) else {
        unreachable!()
    };
    let unknown = Input::Key {
        view: ViewId(9),
        press,
    };
    terminals.input(A, unknown);
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[B"));
}

#[test]
fn the_program_hears_the_focus_under_focus_reports_once_per_change() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("\x1b[?1004h"));
    assert_eq!(
        ears.expect(A).said,
        wrote(b"\x1b[O"),
        "?1004h tells at once"
    );
    let _ = ears.frame(A);
    let focus = |on| Input::Focus {
        view: ViewId(A.0),
        on,
    };
    terminals.input(A, focus(true));
    let _ = ears.frame(A);
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[I"));
    assert!(matches!(ears.expect(A).said, Said::Out(Out::Caret { .. })));
    terminals.input(A, focus(true));
    ears.nothing_more(&terminals, A);
    terminals.input(A, focus(false));
    let _ = ears.frame(A);
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[O"));
    ears.nothing_more(&terminals, A);
}

#[test]
fn what_an_input_method_composes_is_drawn_at_the_cursor_and_the_caret_told_after_it() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("$ "));
    let _ = ears.frame(A);
    let view = ViewId(A.0);
    terminals.input(A, Input::Focus { view, on: true });
    let (focused, _) = ears.frame(A);
    assert_eq!(
        focused.cursor.map(|cursor| (cursor.col, cursor.shape)),
        Some((2, CursorShape::Block))
    );
    let caret = |col| {
        Said::Out(Out::Caret {
            view,
            caret: Caret { row: 0, col },
        })
    };
    assert_eq!(ears.expect(A).said, caret(2));
    terminals.input(
        A,
        Input::Compose {
            view,
            text: "にほ".into(),
        },
    );
    let (composed, _) = ears.frame(A);
    assert_eq!(text(&composed), "$ に ほ", "each on two cells");
    assert_eq!(composed.cursor.map(|cursor| cursor.col), Some(6));
    assert_eq!(ears.expect(A).said, caret(6));
    // The text committed: typed, and the composition gone.
    terminals.input(
        A,
        Input::Compose {
            view,
            text: String::new(),
        },
    );
    assert_eq!(text(&ears.frame(A).0), "$");
    assert_eq!(ears.expect(A).said, caret(2));
    ears.nothing_more(&terminals, A);
}

#[test]
fn a_view_without_the_focus_draws_the_cursor_hollow_and_the_focused_one_blinks() {
    let (terminals, mut ears) = terminals_of_waits(WAITS, SHORT, |_, _| ());
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("x"));
    let shape = |frame: &Frame| frame.cursor.map(|cursor| cursor.shape);
    assert_eq!(shape(&ears.frame(A).0), Some(CursorShape::Hollow));
    let focused = Instant::now();
    terminals.input(
        A,
        Input::Focus {
            view: ViewId(A.0),
            on: true,
        },
    );
    let (shown, _) = ears.frame(A);
    assert_eq!(shape(&shown), Some(CursorShape::Block));
    let _caret = ears.expect(A);
    let (hidden, then) = ears.frame(A);
    assert_eq!(shape(&hidden), None, "the blink's hidden phase");
    assert!(then >= focused + SHORT);
    assert_eq!(shape(&ears.frame(A).0), Some(CursorShape::Block));
}

#[test]
fn a_steady_cursor_the_program_asks_for_shows_at_once_in_the_view_with_the_focus() {
    let (terminals, mut ears) = terminals_of_waits(WAITS, Duration::from_millis(150), |_, _| ());
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    laid_out(&terminals, &mut ears, &[A]);
    terminals.output(A, bytes("x"));
    let shape = |frame: &Frame| frame.cursor.map(|cursor| cursor.shape);
    let _hollow = ears.frame(A);
    terminals.input(
        A,
        Input::Focus {
            view: ViewId(A.0),
            on: true,
        },
    );
    let _shown = ears.frame(A);
    let _caret = ears.expect(A);
    assert_eq!(shape(&ears.frame(A).0), None, "the blink's hidden phase");
    terminals.output(A, bytes("\x1b[2 q"));
    assert_eq!(shape(&ears.frame(A).0), Some(CursorShape::Block));
}

#[test]
fn a_paste_of_the_pasteboard_pastes_its_text_else_its_images_path_else_nothing() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    ears.pasteboard.holds(Some("ls"), Some("/tmp/shot.png"));
    terminals.input(A, Input::Pasteboard { view: None });
    assert_eq!(ears.expect(A).said, wrote(b"ls"), "its text first");
    assert_eq!(ears.expect(A).said, entered_text());
    ears.pasteboard.holds(Some(""), Some("/tmp/shot.png"));
    terminals.input(A, Input::Pasteboard { view: None });
    assert_eq!(ears.expect(A).said, wrote(b"/tmp/shot.png"));
    assert_eq!(ears.expect(A).said, entered_text());
    ears.pasteboard.holds(None, None);
    terminals.input(A, Input::Pasteboard { view: None });
    ears.nothing_more(&terminals, A);
}

#[test]
fn dropped_paths_are_the_persons_text_an_images_bracketed() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    let paths = vec![
        Dropped {
            path: "/tmp/a.png".into(),
            image: true,
        },
        Dropped {
            path: "/src".into(),
            image: false,
        },
    ];
    terminals.input(A, Input::Drop { paths });
    assert_eq!(
        ears.expect(A).said,
        wrote(b"\x1b[200~/tmp/a.png\x1b[201~ /src"),
        "at once: the person's"
    );
    assert_eq!(ears.expect(A).said, entered_text());
    ears.nothing_more(&terminals, A);
}

mod pointer;
mod search;
