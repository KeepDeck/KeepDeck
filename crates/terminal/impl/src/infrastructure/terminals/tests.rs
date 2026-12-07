//! The terminals on real threads, in real time: what each hands out and
//! writes to its PTY, and when. Each test waits for what it expects and
//! listens a little past the machine's timers for what must not come.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::Fact;

use super::{OpenError, Out, Terminals, OUTPUT_IN_FLIGHT};
use crate::domain::clipboard::Clipboard;
use crate::domain::frame::{CellText, Frame};
use crate::domain::keys::{Input, Writer};
use crate::domain::terminal::{Grid, PtyWriter, HOLD, SETTLE};
use crate::domain::theme::{Rgba, TerminalTheme};
use crate::infrastructure::render_loop::lock;

pub(super) const A: SessionId = SessionId(1);
const B: SessionId = SessionId(2);
pub(super) const GRID: Grid = Grid { cols: 20, rows: 5 };

/// How long something expected may take to come.
pub(super) const WAIT: Duration = Duration::from_secs(2);
/// How long to listen for what must not come: past both timers.
const QUIET: Duration = Duration::from_millis(300);

/// The opening of a synchronized update, and its close.
pub(super) const OPEN: &str = "\x1b[?2026h";
const CLOSE: &str = "\x1b[?2026l";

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
        cursor_text: gray(0),
        selection: gray(100),
        ansi: std::array::from_fn(|i| gray(10 * i as u8)),
    }
}

/// The answer to a primary device attributes query (`ESC [ c`).
const DA1: &[u8] = b"\x1b[?1;2c";

/// What a terminal said: through the outlet, or to its PTY.
#[derive(Debug, PartialEq)]
enum Said {
    Out(Out),
    /// Bytes written to its program.
    Wrote(Vec<u8>),
    /// The size its program is to hear.
    Sized(Grid),
}

/// What was heard: from whom, what, and when.
struct Heard {
    session: SessionId,
    said: Said,
    at: Instant,
}

/// A terminal's PTY, heard with what the terminals hand out, in the order
/// the feeder says it.
struct Pty {
    session: SessionId,
    tell: Sender<Heard>,
}

impl Pty {
    fn say(&self, said: Said) {
        let _ = self.tell.send(Heard {
            session: self.session,
            said,
            at: Instant::now(),
        });
    }
}

impl PtyWriter for Pty {
    fn write(&self, bytes: Vec<u8>) {
        self.say(Said::Wrote(bytes));
    }

    fn resize(&self, grid: Grid) {
        self.say(Said::Sized(grid));
    }
}

/// The clipboard the terminals write: every text, in order.
#[derive(Default)]
pub(super) struct Pasteboard(Mutex<Vec<String>>);

impl Clipboard for Pasteboard {
    fn write(&self, text: String) {
        lock(&self.0).push(text);
    }
}

impl Pasteboard {
    /// The texts written so far.
    fn texts(&self) -> Vec<String> {
        lock(&self.0).clone()
    }
}

/// Everything the terminals hand out and write, kept by session until a
/// test asks.
struct Ears {
    heard: Receiver<Heard>,
    kept: Vec<Heard>,
    /// What each PTY made here tells.
    tell: Sender<Heard>,
    /// What went on the clipboard.
    pasteboard: Arc<Pasteboard>,
}

impl Ears {
    /// `session`'s PTY, heard here.
    fn pty(&self, session: SessionId) -> Box<dyn PtyWriter> {
        Box::new(Pty {
            session,
            tell: self.tell.clone(),
        })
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
            if heard.session == session {
                return Some(heard);
            }
            self.kept.push(heard);
        }
    }

    /// The next thing `session` hands out, which must come.
    fn expect(&mut self, session: SessionId) -> Heard {
        self.next(session, WAIT).expect("it comes")
    }

    /// The next Frame `session` hands out, which must come next, and when.
    fn frame(&mut self, session: SessionId) -> (Arc<Frame>, Instant) {
        let heard = self.expect(session);
        match heard.said {
            Said::Out(Out::Frame(frame)) => (frame, heard.at),
            other => panic!("a Frame, not {other:?}"),
        }
    }

    /// Nothing more from `session` for a while.
    fn silent(&mut self, session: SessionId) {
        if let Some(heard) = self.next(session, QUIET) {
            panic!("nothing more, but {:?}", heard.said);
        }
    }
}

/// Terminals whose outlet first runs `first` on each thing handed out — to
/// make it fail, or slow — and what they hand out.
fn terminals_with(first: impl Fn(SessionId, &Out) + Send + Sync + 'static) -> (Terminals, Ears) {
    let (tell, heard) = mpsc::channel();
    let outlet = tell.clone();
    let pasteboard = Arc::new(Pasteboard::default());
    let clipboard = Arc::clone(&pasteboard);
    let terminals = Terminals::new(theme(), 1000, clipboard, move |session, out| {
        first(session, &out);
        let _ = outlet.send(Heard {
            session,
            said: Said::Out(out),
            at: Instant::now(),
        });
    })
    .expect("the packer's thread");
    (
        terminals,
        Ears {
            heard,
            kept: Vec::new(),
            tell,
            pasteboard,
        },
    )
}

fn terminals() -> (Terminals, Ears) {
    terminals_with(|_, _| ())
}

/// How long the outlet takes over each of a slow terminal's Frames: a
/// feeder that lags behind its program, made exact.
const SLOW: Duration = Duration::from_millis(10);

/// Terminals whose outlet takes [`SLOW`] over each of A's Frames.
fn terminals_with_a_slow() -> (Terminals, Ears) {
    terminals_with(|session, out| {
        if session == A && matches!(out, Out::Frame(_)) {
            thread::sleep(SLOW);
        }
    })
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
    terminals.output(A, bytes("one"));
    terminals.output(B, bytes("bee"));
    terminals.output(A, bytes(" two"));
    assert_eq!(text(&ears.frame(A).0), "one", "no wait for more");
    assert_eq!(text(&ears.frame(A).0), "one two");
    assert_eq!(text(&ears.frame(B).0), "bee");
    ears.silent(A);
    ears.silent(B);
}

#[test]
fn output_before_an_opening_is_shown_at_once_and_the_update_whole() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    let sent = Instant::now();
    terminals.output(A, bytes(&format!("XY{OPEN}AB")));
    let (before, at) = ears.frame(A);
    assert_eq!(text(&before), "XY", "what came before the opening, alone");
    assert!(at < sent + HOLD, "at once, not at the timeout");
    terminals.output(A, bytes(&format!("CD{CLOSE}")));
    assert_eq!(text(&ears.frame(A).0), "XYABCD", "the update whole");
    ears.silent(A);
}

#[test]
fn the_timeout_counts_from_the_last_opening() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, bytes(&format!("{OPEN}A")));
    assert_eq!(text(&ears.frame(A).0), "", "what stood before the opening");
    thread::sleep(Duration::from_millis(100));
    // A second opening that ends its piece.
    let again = Instant::now();
    terminals.output(A, bytes(&format!("B{OPEN}")));
    let (shown, at) = ears.frame(A);
    assert_eq!(text(&shown), "AB");
    assert!(
        at >= again + HOLD,
        "held {:?} after the last opening",
        at - again
    );
    assert!(at < again + Duration::from_millis(500), "and then shown");
    ears.silent(A);
}

#[test]
fn the_screen_resizes_at_once_and_the_pty_hears_the_last_size_after_quiet() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    let sizes = [
        Grid { cols: 30, rows: 6 },
        Grid { cols: 25, rows: 8 },
        Grid { cols: 40, rows: 10 },
    ];
    terminals.resize(A, sizes[0]);
    terminals.resize(A, sizes[1]);
    let last = Instant::now();
    terminals.resize(A, sizes[2]);
    for grid in sizes {
        let (frame, at) = ears.frame(A);
        assert_eq!(frame.rows.len(), usize::from(grid.rows));
        assert_eq!(frame.rows[0].cells.len(), usize::from(grid.cols));
        assert!(at < last + SETTLE, "at once");
    }
    let heard = ears.expect(A);
    assert_eq!(heard.said, Said::Sized(sizes[2]), "only the last size");
    assert!(
        heard.at >= last + SETTLE,
        "after {:?} of quiet",
        heard.at - last
    );
    ears.silent(A);
}

#[test]
fn the_history_limit_reaches_every_screen_open_and_opened_after() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.set_history_limit(2);
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    let tall = Grid {
        cols: GRID.cols,
        rows: 3 * GRID.rows,
    };
    for session in [A, B] {
        terminals.output(session, lines(0..20));
        let _ = ears.frame(session);
        // Grown, the screen takes back the lines its history kept.
        terminals.resize(session, tall);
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
    let (terminals, mut ears) = terminals_with_a_slow();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    let grid = Grid { cols: 30, rows: 6 };
    let resized = Instant::now();
    terminals.resize(A, grid);
    // Output that takes the feeder four waits to read.
    let pieces = 4 * SETTLE.as_millis() / SLOW.as_millis();
    for _ in 0..pieces {
        terminals.output(A, bytes("x"));
    }
    let mut frames = 0;
    let heard = loop {
        let heard = ears.expect(A);
        match heard.said {
            Said::Out(Out::Frame(_)) => frames += 1,
            _ => break heard,
        }
    };
    assert_eq!(heard.said, Said::Sized(grid));
    assert!(frames < pieces, "amid the backlog, after {frames} Frames");
    assert!(heard.at >= resized + SETTLE, "after the wait");
    assert!(
        heard.at < resized + SETTLE + QUIET / 2,
        "within about one piece of the wait: {:?}",
        heard.at - resized
    );
}

#[test]
fn a_panic_takes_down_one_terminal_and_the_others_go_on() {
    let first = AtomicBool::new(true);
    let (terminals, mut ears) = terminals_with(move |session, out| {
        if session == A && matches!(out, Out::Frame(_)) && first.swap(false, Ordering::SeqCst) {
            panic!("the outlet fails");
        }
    });
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.open(B, GRID, ears.pty(B)).expect("B opens");
    terminals.output(A, bytes("alpha"));
    assert_eq!(ears.expect(A).said, Said::Out(Out::Fell));
    terminals.output(A, bytes("more\x1b[c"));
    terminals.output(B, bytes("beta"));
    assert_eq!(text(&ears.frame(B).0), "beta", "the others go on");
    // The fallen one's program still hears its size, and nothing else
    // comes from it: no Frame, no answer, no input written, no second fall.
    terminals.input(A, paste("ls", true));
    let grid = Grid { cols: 30, rows: 6 };
    terminals.resize(A, grid);
    assert_eq!(ears.expect(A).said, Said::Sized(grid));
    assert!(running_comes_to(&terminals, 2), "both feeders run");
    // A release still frees it: its feeder ends, and B's goes on.
    terminals.release(A);
    assert_eq!(ears.expect(A).said, Said::Out(Out::Freed));
    assert!(
        running_comes_to(&terminals, 1),
        "the fallen one's feeder ends"
    );
    terminals.output(B, bytes(" gamma"));
    assert_eq!(text(&ears.frame(B).0), "beta gamma");
    ears.silent(A);
}

#[test]
fn an_exited_terminal_still_shows_and_a_released_one_hands_out_nothing() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, bytes("done"));
    assert_eq!(text(&ears.frame(A).0), "done");
    terminals.exited(A);
    let grid = Grid { cols: 30, rows: 6 };
    terminals.resize(A, grid);
    let (frame, _) = ears.frame(A);
    assert_eq!(frame.rows.len(), usize::from(grid.rows), "it still shows");
    assert_eq!(text(&frame), "done");
    ears.silent(A);
    terminals.release(A);
    assert_eq!(ears.expect(A).said, Said::Out(Out::Freed));
    terminals.output(A, bytes("late"));
    terminals.resize(A, GRID);
    ears.silent(A);
}

#[test]
fn closing_ends_a_feeder_before_its_backlog() {
    let (terminals, ears) = terminals_with_a_slow();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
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
    let (terminals, ears) = terminals_with_a_slow();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    for _ in 0..Duration::from_secs(1).as_millis() / SLOW.as_millis() {
        terminals.output(A, bytes("x"));
    }
    terminals.release(A);
    drop(terminals);
    // What came before the close; then no feeder holds the outlet or its
    // PTY, and the test lets go of its own.
    let Ears { heard, tell, .. } = ears;
    drop(tell);
    while heard.try_recv().is_ok() {}
    assert_eq!(
        heard.try_recv().err(),
        Some(TryRecvError::Disconnected),
        "nothing is handed out after the close"
    );
}

#[test]
fn a_query_is_answered_right_after_its_piece_and_inside_an_update_at_once() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, bytes("ab\x1b[cd"));
    assert_eq!(
        ears.expect(A).said,
        wrote(DA1),
        "the answer, after its piece"
    );
    assert_eq!(text(&ears.frame(A).0), "abd");
    let sent = Instant::now();
    terminals.output(A, bytes(&format!("{OPEN}\x1b[c")));
    assert_eq!(
        text(&ears.frame(A).0),
        "abd",
        "what stood before the opening"
    );
    let answer = ears.expect(A);
    assert_eq!(answer.said, wrote(DA1));
    assert!(
        answer.at < sent + HOLD,
        "an open update holds the Frame, not the answer"
    );
}

#[test]
fn answers_and_input_reach_the_pty_in_the_order_they_arose() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.output(A, bytes("\x1b[c"));
    terminals.input(A, paste("ls", true));
    terminals.input(A, paste("pwd", false));
    assert_eq!(ears.expect(A).said, wrote(DA1));
    let _ = ears.frame(A);
    assert_eq!(ears.expect(A).said, wrote(b"ls"), "the paste");
    assert_eq!(ears.expect(A).said, wrote(b"\r"), "Enter, on its own");
    assert_eq!(ears.expect(A).said, wrote(b"pwd"), "the next input after");
    ears.silent(A);
}

#[test]
fn a_paste_is_bracketed_once_the_program_set_bracketed_paste() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    terminals.input(A, paste("a\nb", false));
    assert_eq!(ears.expect(A).said, wrote(b"a\rb"));
    terminals.output(A, bytes("\x1b[?2004h"));
    let _ = ears.frame(A);
    terminals.input(A, paste("a\nb", false));
    assert_eq!(ears.expect(A).said, wrote(b"\x1b[200~a\rb\x1b[201~"));
    ears.silent(A);
}

#[test]
fn what_the_program_reports_is_handed_out_as_read_and_a_title_only_when_new() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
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
    ears.silent(A);
}

#[test]
fn what_the_program_writes_for_the_clipboard_goes_there_and_not_out() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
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
    ears.silent(A);
}

#[test]
fn a_release_answers_whether_a_terminal_was_open() {
    let (terminals, ears) = terminals();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
    assert!(terminals.release(A), "A was open");
    assert!(!terminals.release(A), "A is released already");
    assert!(!terminals.release(B), "B never opened");
}

/// Terminals whose outlet holds A's first Frame until the gate opens (or
/// [`WAIT`] passes): A's feeder reads nothing meanwhile. The gate, the
/// terminals, and what they hand out.
fn terminals_with_a_gate() -> (Sender<()>, Terminals, Ears) {
    let (open, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(Some(gate));
    let (terminals, ears) = terminals_with(move |session, out| {
        if session == A && matches!(out, Out::Frame(_)) {
            let first = lock(&gate).take();
            if let Some(gate) = first {
                let _ = gate.recv_timeout(WAIT);
            }
        }
    });
    (open, terminals, ears)
}

/// A's output in flight brought to the bound while its feeder is held at
/// the gate: a piece it is reading, and the bound's worth after it.
fn a_held_at_the_bound() -> (Sender<()>, Arc<Terminals>, Ears) {
    let (open, terminals, ears) = terminals_with_a_gate();
    terminals.open(A, GRID, ears.pty(A)).expect("A opens");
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
    assert_eq!(text(&ears.frame(A).0), "x");
    let _ = ears.frame(A);
    let shown = text(&ears.frame(A).0);
    assert!(shown.ends_with("yyyyz"), "nothing lost: {shown:?}");
    ears.silent(A);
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
        returned.recv_timeout(QUIET),
        Ok(()),
        "the release lets it go, the feeder still held"
    );
    let start = Instant::now();
    terminals.output(A, vec![b'w'; 2 * OUTPUT_IN_FLIGHT]);
    assert!(start.elapsed() < QUIET, "a released session never waits");
    open.send(()).expect("the gate");
    // What came before the release is still read, then the word that it is
    // freed; nothing after it.
    assert_eq!(text(&ears.frame(A).0), "x");
    assert!(text(&ears.frame(A).0).ends_with("yyyy"));
    assert_eq!(ears.expect(A).said, Said::Out(Out::Freed));
    ears.silent(A);
}
