//! What the history costs a terminal under each window: the real feeder,
//! through the terminals' public API, writing its history to a temporary
//! directory of its own, fed one synthetic stream — agent-like output with
//! SGR, lines wider than the terminal and Unicode, from a fixed seed, the
//! same on every run and for every window (`support/agent.rs`).
//!
//! The window is chosen when the bench is built, never at run time: the
//! `bench-window` feature makes the crate read `KEEPDECK_BENCH_WINDOW_ROWS`
//! (2000, 5000 or 10000) while it compiles, and the bench prints the window
//! the library was built with. An ordinary build has no such feature and
//! keeps 5 000 rows.
//!
//!     KEEPDECK_BENCH_WINDOW_ROWS=2000 cargo bench -p keepdeck-terminal \
//!         --features bench-window --bench history_window -- \
//!         --history 1000000 --terminals 4 --cols 120
//!
//! Options, after `--`: `--history` rows each terminal keeps (100000 by
//! default; 1000000 for a million), set through `set_history_limit`;
//! `--lines` each terminal is fed (as many as `--history` by default);
//! `--terminals` (1), `--cols` (120) and `--rows` (40) of each; `--fill-secs`
//! (600) and `--settle-secs` (60), how long the feeding and the history's
//! background writes are waited for.
//!
//! Each terminal is fed by a thread of its own in 64 KiB pieces made as they
//! go, the stream never held whole, and shown in a view of its size on a
//! display that drops its Frames; its PTY and the clipboard drop everything.
//! No process, PTY, agent, network or profile is involved. A title (OSC 2)
//! no line carries closes each terminal's stream: the feeder reports it once
//! it read every piece before it, which is the bench's check that the whole
//! volume was processed. The fill's time runs from the first piece to the
//! last terminal's title. Then what the history files take is read until it
//! holds still for a second — the writes behind the feeders done — and,
//! when the stream is plainly beyond the window (the lines a terminal keeps
//! at least twice the window), every terminal has files: an empty or partial
//! reading is no end. Or the time runs out.
//!
//! Only a clean run compares. From the start to the end of that wait, what
//! each terminal reports is heard, after its closing title too: a history
//! that lost lines (`HistoryLost`, which lines past the depth limit are
//! not) stays lost whatever it says after, and a screen that fell stays
//! fallen. Exit 0 when every terminal was fed, its history settled, and none
//! lost lines, fell, lacks the files it should have, or has files whose
//! removal failed; 1 when any did — each terminal's reasons are printed — or
//! on an error (a terminal not opened, the feeding not done in time); 2 when
//! the history's writes did not settle in time and nothing else went wrong.
//! The last reading is printed either way. Run by hand; no threshold is
//! checked.

#[path = "support/agent.rs"]
mod agent;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use keepdeck_lifecycle_api::SessionId;
use keepdeck_terminal::domain::display::{Drawn, FrameSource, TerminalDisplay};
use keepdeck_terminal::domain::frame::Frame;
use keepdeck_terminal::domain::layout::{CssRect, Epoch, Layout, Placed, ViewId, ViewTerminal};
use keepdeck_terminal::domain::metrics::CellMetrics;
use keepdeck_terminal::domain::terminal::Grid;
use keepdeck_terminal::infrastructure::packer::HistoryUsage;
use keepdeck_terminal::infrastructure::terminals::{Out, Terminals, HISTORY_WINDOW_ROWS};
use keepdeck_vt::Fact;

use agent::{theme, Discard, Output};

/// The stream's seed; terminal `n` is fed from `SEED + n`.
const SEED: u64 = 0x6b65_6570_6465_636b;
/// How much each piece handed to a terminal holds, at least.
const PIECE: usize = 64 << 10;
/// The title that closes each terminal's stream; no line carries one.
const END: &str = "keepdeck-history-window-end";
/// How often what the history files take is read while it settles, and how
/// long it must hold still.
const POLL: Duration = Duration::from_millis(100);
const STILL: Duration = Duration::from_secs(1);
/// A 16 × 32 px cell at 2×: 8 × 16 CSS px a cell.
const CELL: CellMetrics = CellMetrics {
    width: 16,
    height: 32,
};
const SCALE: f64 = 2.0;
const MB: f64 = 1e6;

struct Options {
    history: usize,
    lines: usize,
    terminals: u64,
    grid: Grid,
    fill: Duration,
    settle: Duration,
}

impl Options {
    /// The options after `--`; what cargo itself passes (`--bench`) is
    /// left alone.
    fn read() -> Result<Self, String> {
        let mut history = 100_000;
        let mut lines = None;
        let mut terminals = 1;
        let mut cols = 120;
        let mut rows = 40;
        let mut fill = 600;
        let mut settle = 60;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = |name: &str| -> Result<u64, String> {
                let given = args.next().ok_or(format!("{name} needs a value"))?;
                given
                    .parse()
                    .map_err(|_| format!("{name}: {given:?} is not a whole number"))
            };
            match arg.as_str() {
                "--history" => history = value("--history")? as usize,
                "--lines" => lines = Some(value("--lines")? as usize),
                "--terminals" => terminals = value("--terminals")?,
                "--cols" => cols = value("--cols")?,
                "--rows" => rows = value("--rows")?,
                "--fill-secs" => fill = value("--fill-secs")?,
                "--settle-secs" => settle = value("--settle-secs")?,
                "--bench" => {}
                other => return Err(format!("unknown option {other:?}")),
            }
        }
        let cols = u16::try_from(cols).map_err(|_| "--cols is too large".to_string())?;
        let rows = u16::try_from(rows).map_err(|_| "--rows is too large".to_string())?;
        if cols < 20 || rows < 2 || terminals == 0 || history == 0 {
            return Err("--cols ≥ 20, --rows ≥ 2, --terminals ≥ 1, --history ≥ 1".into());
        }
        Ok(Self {
            history,
            lines: lines.unwrap_or(history),
            terminals,
            grid: Grid { cols, rows },
            fill: Duration::from_secs(fill),
            settle: Duration::from_secs(settle),
        })
    }
}

/// What a terminal told the bench.
enum Heard {
    /// Its feeder read its stream to the end.
    Done(SessionId),
    /// A panic took its screen down.
    Fell(SessionId),
    /// Its history lost lines for want of memory or of room on the disk.
    Lost(SessionId),
}

/// What went wrong with one terminal, as heard and read: kept once heard,
/// whatever it says after.
#[derive(Default)]
struct Faults {
    fell: bool,
    lost: bool,
}

/// Every terminal's faults, from all it reported so far.
#[derive(Default)]
struct Watch(BTreeMap<u64, Faults>);

impl Watch {
    /// `heard` taken in; whether it was a terminal's closing title.
    fn take(&mut self, heard: Heard) -> Option<SessionId> {
        match heard {
            Heard::Done(session) => return Some(session),
            Heard::Fell(session) => self.0.entry(session.0).or_default().fell = true,
            Heard::Lost(session) => self.0.entry(session.0).or_default().lost = true,
        }
        None
    }

    /// Whatever the terminals reported since, taken in.
    fn drain(&mut self, heard: &Receiver<Heard>) {
        while let Ok(heard) = heard.try_recv() {
            self.take(heard);
        }
    }

    fn fell(&self, session: SessionId) -> bool {
        self.0.get(&session.0).is_some_and(|faults| faults.fell)
    }

    fn lost(&self, session: SessionId) -> bool {
        self.0.get(&session.0).is_some_and(|faults| faults.lost)
    }
}

/// The display the terminals are shown on: their Frames dropped.
struct Shown;

impl TerminalDisplay for Shown {
    fn connect(&self) {}

    fn place(&self, _: Layout) {}

    fn show(&self, _: ViewId, _: Arc<Frame>, _: FrameSource) {}

    fn release(&self, _: ViewId) {}

    fn forget(&self, _: ViewId) {}

    fn drawn(&self, _: ViewId) -> Option<Drawn> {
        None
    }
}

/// A directory of the bench's own under the system's temporary one, as the
/// history's owner makes it (only its user may enter), gone with it.
struct HistoryDir(PathBuf);

impl HistoryDir {
    fn new() -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "keepdeck-history-window-{}-{nanos}",
            std::process::id()
        ));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&path)
            .map_err(|e| format!("the history directory {}: {e}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for HistoryDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Each terminal opened and shown in a view of its size, side by side.
fn open(terminals: &Terminals, options: &Options) -> Result<Vec<SessionId>, String> {
    let sessions: Vec<SessionId> = (1..=options.terminals).map(SessionId).collect();
    let width = f64::from(options.grid.cols) * f64::from(CELL.width) / SCALE;
    let height = f64::from(options.grid.rows) * f64::from(CELL.height) / SCALE;
    let mut shown = Vec::with_capacity(sessions.len());
    let mut views = Vec::with_capacity(sessions.len());
    for (at, &session) in sessions.iter().enumerate() {
        terminals
            .open(session, options.grid, Box::new(Discard))
            .map_err(|e| format!("terminal {}: not opened: {e:?}", session.0))?;
        let view = ViewId(session.0);
        shown.push(Placed {
            view,
            rect: CssRect {
                x: width * at as f64,
                y: 0.0,
                width,
                height,
            },
            clip: None,
        });
        views.push(ViewTerminal {
            view,
            session,
            form: None,
            input: at == 0,
        });
    }
    terminals.layout(
        Layout {
            epoch: Epoch(1),
            shown,
            ghost: None,
            blur: 0.0,
            gone: Vec::new(),
            held: false,
            stage: None,
        },
        &views,
    );
    Ok(sessions)
}

/// `session` fed `lines` lines of its stream, then the closing title:
/// bytes and lines handed over.
fn feed(terminals: &Terminals, session: SessionId, grid: Grid, lines: usize) -> (usize, usize) {
    let mut output = Output::new(SEED + session.0, grid, true);
    let (mut bytes, mut sent) = (0, 0);
    while sent < lines {
        let (piece, count) = output.take(PIECE);
        bytes += piece.len();
        sent += count;
        terminals.output(session, piece);
    }
    terminals.output(session, format!("\x1b]2;{END}\x07").into_bytes());
    (bytes, sent)
}

/// Whether `session` has history files in `usage`.
fn has_files(usage: &HistoryUsage, session: SessionId) -> bool {
    usage
        .sessions
        .iter()
        .any(|row| row.session == session && row.usage.files > 0)
}

/// What the history files take, read until it holds still for [`STILL`]
/// and, when `expected`, each of `sessions` has files — what the terminals
/// report heard all the while: the last reading, when it last changed, and
/// whether it settled within `limit`.
fn settled(
    terminals: &Terminals,
    sessions: &[SessionId],
    expected: bool,
    watch: &mut Watch,
    heard: &Receiver<Heard>,
    limit: Duration,
) -> (HistoryUsage, Duration, bool) {
    let start = Instant::now();
    let mut last = terminals.history_usage();
    let mut changed = Duration::ZERO;
    loop {
        thread::sleep(POLL);
        watch.drain(heard);
        let now = terminals.history_usage();
        if now != last {
            last = now;
            changed = start.elapsed();
        } else if start.elapsed() - changed >= STILL
            && (!expected || sessions.iter().all(|&session| has_files(&last, session)))
        {
            return (last, changed, true);
        }
        if start.elapsed() >= limit {
            return (last, changed, false);
        }
    }
}

/// Why `session` is no clean run, if it is not.
fn reasons(
    usage: &HistoryUsage,
    watch: &Watch,
    session: SessionId,
    expected: bool,
) -> Vec<&'static str> {
    let mut reasons = Vec::new();
    if watch.fell(session) {
        reasons.push("its screen fell");
    }
    if watch.lost(session) {
        reasons.push("its history lost lines");
    }
    if expected && !has_files(usage, session) {
        reasons.push("no history files, though its lines are well beyond the window");
    }
    let stuck = usage
        .sessions
        .iter()
        .any(|row| row.session == session && row.usage.stuck > 0);
    if stuck {
        reasons.push("files whose removal failed");
    }
    reasons
}

fn report(usage: &HistoryUsage) {
    let total = &usage.total;
    println!(
        "history files: {} files, {:.1} MB written, {} on disk; pending {:.1} MB (held {:.1}, stuck {:.1})",
        total.files,
        total.bytes as f64 / MB,
        total
            .allocated
            .map_or("unknown".to_string(), |bytes| format!("{:.1} MB", bytes as f64 / MB)),
        total.pending as f64 / MB,
        total.held as f64 / MB,
        total.stuck as f64 / MB,
    );
    for row in &usage.sessions {
        println!(
            "  terminal {} (generation {}{}): {} files, {:.1} MB",
            row.session.0,
            row.generation,
            if row.leaving { ", leaving" } else { "" },
            row.usage.files,
            row.usage.bytes as f64 / MB,
        );
    }
}

fn run(options: &Options) -> Result<Run, String> {
    let dir = HistoryDir::new()?;
    let (tell, heard) = mpsc::channel();
    let tell = Mutex::new(tell);
    let out = move |session: SessionId, out: Out| {
        let heard = match out {
            Out::Fact(Fact::Title(title)) if title == END => Heard::Done(session),
            Out::Fell => Heard::Fell(session),
            Out::HistoryLost { lost: true } => Heard::Lost(session),
            _ => return,
        };
        let _ = tell.lock().map(|tell| tell.send(heard));
    };
    let terminals = Terminals::new_with_history(
        theme(),
        options.history,
        Arc::new(Discard),
        out,
        Some(dir.0.clone()),
    )
    .map_err(|e| format!("the terminals: {e}"))?;
    terminals.set_history_limit(options.history);
    terminals.attach(Arc::new(Shown));
    terminals.metrics(CELL, SCALE);
    let sessions = open(&terminals, options)?;

    println!(
        "window {HISTORY_WINDOW_ROWS} rows (as built); history {} rows; {} terminal(s) of {}×{}; {} lines each, seed {SEED:#x}; history in {}",
        options.history,
        options.terminals,
        options.grid.cols,
        options.grid.rows,
        options.lines,
        dir.0.display(),
    );

    let start = Instant::now();
    let handed: Result<Vec<(usize, usize)>, String> = thread::scope(|scope| {
        let feeding: Vec<_> = sessions
            .iter()
            .map(|&session| {
                let terminals = &terminals;
                scope.spawn(move || feed(terminals, session, options.grid, options.lines))
            })
            .collect();
        feeding
            .into_iter()
            .map(|feeding| feeding.join().map_err(|_| "a feeding thread panicked".to_string()))
            .collect()
    });
    let handed = handed?;
    let mut watch = Watch::default();
    let mut left: BTreeSet<u64> = sessions.iter().map(|session| session.0).collect();
    while !left.is_empty() {
        // A fallen screen reads no more: its closing title never comes.
        left.retain(|&session| !watch.fell(SessionId(session)));
        if left.is_empty() {
            break;
        }
        let limit = options.fill.saturating_sub(start.elapsed());
        match heard.recv_timeout(limit) {
            Ok(heard) => {
                if let Some(session) = watch.take(heard) {
                    left.remove(&session.0);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                return Err(format!(
                    "terminal(s) {left:?} not read to the end within {} s",
                    options.fill.as_secs()
                ))
            }
            Err(RecvTimeoutError::Disconnected) => return Err("the terminals closed".into()),
        }
    }
    let fill = start.elapsed();
    let bytes: usize = handed.iter().map(|(bytes, _)| bytes).sum();
    let lines: usize = handed.iter().map(|(_, lines)| lines).sum();
    println!(
        "filled: {lines} lines, {:.1} MB read by every feeder in {:.2} s ({:.1} MB/s)",
        bytes as f64 / MB,
        fill.as_secs_f64(),
        bytes as f64 / MB / fill.as_secs_f64(),
    );

    // Plainly beyond the window: a terminal that keeps at least twice the
    // window's rows in lines, each a row at the least, must have written
    // some to the disk.
    let expected = options.lines.min(options.history) >= 2 * HISTORY_WINDOW_ROWS;
    let (usage, changed, still) =
        settled(&terminals, &sessions, expected, &mut watch, &heard, options.settle);
    watch.drain(&heard);
    if still {
        println!(
            "history writes settled: last change {:.2} s after the fill",
            changed.as_secs_f64()
        );
    } else {
        println!(
            "history writes NOT settled within {} s (last change {:.2} s after the fill{}); the last reading:",
            options.settle.as_secs(),
            changed.as_secs_f64(),
            if expected { ", files awaited from every terminal" } else { "" },
        );
    }
    report(&usage);
    let mut clean = true;
    for &session in &sessions {
        let reasons = reasons(&usage, &watch, session, expected);
        if !reasons.is_empty() {
            clean = false;
            println!("terminal {}: NOT CLEAN — {}", session.0, reasons.join("; "));
        }
    }

    for session in sessions {
        terminals.release(session);
    }
    drop(terminals);
    drop(dir);
    Ok(if !clean {
        Run::Faulty
    } else if still {
        Run::Clean
    } else {
        Run::Unsettled
    })
}

/// What a run came to, apart from an error.
enum Run {
    /// Fed, settled, and nothing went wrong: a run to compare.
    Clean,
    /// A terminal lost lines, fell, lacks files or has stuck ones.
    Faulty,
    /// Nothing went wrong, but the writes did not settle in time.
    Unsettled,
}

fn main() -> ExitCode {
    let options = match Options::read() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("history_window: {error}");
            return ExitCode::FAILURE;
        }
    };
    match run(&options) {
        Ok(Run::Clean) => ExitCode::SUCCESS,
        Ok(Run::Faulty) => ExitCode::FAILURE,
        Ok(Run::Unsettled) => ExitCode::from(2),
        Err(error) => {
            eprintln!("history_window: {error}");
            ExitCode::FAILURE
        }
    }
}
