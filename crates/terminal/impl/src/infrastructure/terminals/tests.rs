//! The terminals on real threads, in real time: what each hands out, and
//! when. Each test waits for what it expects and listens a little past the
//! machine's timers for what must not come.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use keepdeck_lifecycle_api::SessionId;

use super::{OpenError, Out, Terminals};
use crate::domain::frame::{CellText, Frame};
use crate::domain::terminal::{Grid, HOLD, SETTLE};
use crate::domain::theme::{Rgba, TerminalTheme};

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

/// What the outlet heard: from whom, what, and when.
struct Heard {
    session: SessionId,
    out: Out,
    at: Instant,
}

/// Everything the terminals hand out, kept by session until a test asks.
struct Ears {
    heard: Receiver<Heard>,
    kept: Vec<Heard>,
}

impl Ears {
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
        match heard.out {
            Out::Frame(frame) => (frame, heard.at),
            other => panic!("a Frame, not {other:?}"),
        }
    }

    /// Nothing more from `session` for a while.
    fn silent(&mut self, session: SessionId) {
        if let Some(heard) = self.next(session, QUIET) {
            panic!("nothing more, but {:?}", heard.out);
        }
    }
}

/// Terminals whose outlet first runs `first` on each thing handed out — to
/// make it fail, or slow — and what they hand out.
fn terminals_with(first: impl Fn(SessionId, &Out) + Send + Sync + 'static) -> (Terminals, Ears) {
    let (tell, heard) = mpsc::channel();
    let terminals = Terminals::new(theme(), 1000, move |session, out| {
        first(session, &out);
        let _ = tell.send(Heard {
            session,
            out,
            at: Instant::now(),
        });
    })
    .expect("the packer's thread");
    (
        terminals,
        Ears {
            heard,
            kept: Vec::new(),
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
    while Arc::strong_count(&terminals.out) - 1 != count {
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

/// Lines `numbers`, one row each.
pub(super) fn lines(numbers: Range<usize>) -> Vec<u8> {
    let text: String = numbers.map(|n| format!("line {n}\r\n")).collect();
    text.into_bytes()
}

#[test]
fn each_terminal_shows_its_own_output_and_each_piece_its_own_frame() {
    let (terminals, mut ears) = terminals();
    terminals.open(A, GRID).expect("A opens");
    terminals.open(B, GRID).expect("B opens");
    assert_eq!(terminals.open(A, GRID), Err(OpenError::Open));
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
    terminals.open(A, GRID).expect("A opens");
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
    terminals.open(A, GRID).expect("A opens");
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
    terminals.open(A, GRID).expect("A opens");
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
    assert_eq!(heard.out, Out::PtySize(sizes[2]), "only the last size");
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
    terminals.open(A, GRID).expect("A opens");
    terminals.set_history_limit(2);
    terminals.open(B, GRID).expect("B opens");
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
    terminals.open(A, GRID).expect("A opens");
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
        match heard.out {
            Out::Frame(_) => frames += 1,
            _ => break heard,
        }
    };
    assert_eq!(heard.out, Out::PtySize(grid));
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
    terminals.open(A, GRID).expect("A opens");
    terminals.open(B, GRID).expect("B opens");
    terminals.output(A, bytes("alpha"));
    assert_eq!(ears.expect(A).out, Out::Fell);
    terminals.output(A, bytes("more"));
    terminals.output(B, bytes("beta"));
    assert_eq!(text(&ears.frame(B).0), "beta", "the others go on");
    // The fallen one's program still hears its size, and nothing else
    // comes from it: no Frame, no second fall.
    let grid = Grid { cols: 30, rows: 6 };
    terminals.resize(A, grid);
    assert_eq!(ears.expect(A).out, Out::PtySize(grid));
    assert!(running_comes_to(&terminals, 2), "both feeders run");
    // A release still frees it: its feeder ends, and B's goes on.
    terminals.release(A);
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
    terminals.open(A, GRID).expect("A opens");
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
    terminals.output(A, bytes("late"));
    terminals.resize(A, GRID);
    ears.silent(A);
}

#[test]
fn closing_ends_a_feeder_before_its_backlog() {
    let (terminals, _ears) = terminals_with_a_slow();
    terminals.open(A, GRID).expect("A opens");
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
    terminals.open(A, GRID).expect("A opens");
    for _ in 0..Duration::from_secs(1).as_millis() / SLOW.as_millis() {
        terminals.output(A, bytes("x"));
    }
    terminals.release(A);
    drop(terminals);
    // What came before the close; then no feeder holds the outlet.
    while ears.heard.try_recv().is_ok() {}
    assert_eq!(
        ears.heard.try_recv().err(),
        Some(TryRecvError::Disconnected),
        "nothing is handed out after the close"
    );
}
