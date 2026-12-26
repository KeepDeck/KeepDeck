//! What a terminal's feeder costs with no coalescing: every piece of output
//! read, decided and, outside a synchronized update, shown as a Frame built
//! on the feeder's thread. Through the terminals' public API, at 120×40 with
//! 10 000 rows of history, on agent-like output with SGR made by a seeded
//! generator (the same on every run), with no queries:
//!
//! 1. a heavy agent, 311 KB/s in 4 KiB pieces for 5 s: the process's CPU as
//!    a share of one core, and Frames a second;
//! 2. a flood of 100 MB in 4 KiB and in 64 KiB pieces, as fast as the feeder
//!    takes them, done when every piece's Frame is out: MB/s, CPU seconds,
//!    Frames and CPU µs a Frame;
//! 3. the same bytes through a bare emulator (read and frame closed, no
//!    Frame), for the share of the rest — the Frame, its hand-over and the
//!    packing.
//!
//! Each terminal writes to a PTY that drops everything, and is shown in one
//! view of its size on a display that only counts its Frames. The output,
//! the colours and the PTY are `support/agent.rs`'s, which the first show's
//! bench is fed by too.
//!
//! The CPU is the whole process's (`getrusage`): the feeder, the history's
//! packer, and this thread, which only hands the pieces over and waits.
//! Run once by hand, `cargo bench -p keepdeck-terminal --bench feeder`; no
//! threshold is checked.

#[cfg(target_os = "macos")]
#[path = "support/agent.rs"]
mod agent;

#[cfg(target_os = "macos")]
fn main() {
    measure::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod measure {
    use std::hint::black_box;
    use std::mem::MaybeUninit;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use keepdeck_lifecycle_api::SessionId;
    use keepdeck_terminal::domain::display::{Drawn, FrameSource, TerminalDisplay};
    use keepdeck_terminal::domain::frame::Frame;
    use keepdeck_terminal::domain::layout::{CssRect, Epoch, Layout, Placed, ViewId, ViewTerminal};
    use keepdeck_terminal::domain::metrics::CellMetrics;
    use keepdeck_terminal::domain::terminal::{setup, Grid, WAITS};
    use keepdeck_terminal::domain::views::BLINK;
    use keepdeck_terminal::infrastructure::terminals::Terminals;
    use keepdeck_vt::VtEmulator;

    use crate::agent::{theme, Discard, Output};

    const GRID: Grid = Grid {
        cols: 120,
        rows: 40,
    };
    const HISTORY: usize = 10_000;
    /// A heavy agent's output, bytes a second (311 KB/s).
    const HEAVY: f64 = 311_000.0;
    const PACED: Duration = Duration::from_secs(5);
    const FLOOD: usize = 100_000_000;
    const SMALL: usize = 4 << 10;
    const LARGE: usize = 64 << 10;
    const MB: f64 = 1e6;
    /// The output's seed.
    const SEED: u64 = 0x6b65_6570_6465_636b;

    /// The process's CPU time so far, user and system.
    fn cpu() -> Duration {
        let mut usage = MaybeUninit::<libc::rusage>::zeroed();
        // SAFETY: getrusage writes a rusage into the buffer.
        let status = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
        assert_eq!(status, 0, "getrusage");
        // SAFETY: written above.
        let usage = unsafe { usage.assume_init() };
        let time = |at: libc::timeval| Duration::new(at.tv_sec as u64, at.tv_usec as u32 * 1000);
        time(usage.ru_utime) + time(usage.ru_stime)
    }

    /// The display the terminals are shown on: a word for every Frame.
    struct Count(Mutex<Sender<()>>);

    impl TerminalDisplay for Count {
        fn connect(&self) {}

        fn place(&self, _: Layout) {}

        fn show(&self, _: ViewId, _: Arc<Frame>, _: FrameSource) {
            let _ = self.0.lock().map(|tell| tell.send(()));
        }

        fn release(&self, _: ViewId) {}

        fn forget(&self, _: ViewId) {}

        fn drawn(&self, _: ViewId) -> Option<Drawn> {
            None
        }
    }

    /// The terminals, and a word for every Frame they show.
    fn terminals() -> (Terminals, Receiver<()>) {
        let (tell, frames) = mpsc::channel();
        let terminals =
            Terminals::new(theme(), HISTORY, WAITS, BLINK, Arc::new(Discard), |_| Vec::new(), |_, _| ())
                .expect("the packer's thread");
        terminals.attach(Arc::new(Count(Mutex::new(tell))));
        // A 16 × 32 px cell at 2×, which a view's 960 × 640 hole holds
        // [`GRID`] of.
        terminals.metrics(
            CellMetrics {
                width: 16,
                height: 32,
            },
            2.0,
        );
        (terminals, frames)
    }

    /// `pieces` handed to a new terminal shown in a view of its size by
    /// `hand`, every Frame waited for: the wall time, the CPU time and the
    /// Frames.
    fn fed(
        terminals: &Terminals,
        frames: &Receiver<()>,
        session: SessionId,
        hand: impl FnOnce(&dyn Fn(Vec<u8>)) -> usize,
    ) -> (Duration, Duration, usize) {
        terminals
            .open(session, GRID, Box::new(Discard))
            .expect("a feeder");
        let view = ViewId(session.0);
        let hole = Placed {
            view,
            rect: CssRect {
                x: 0.0,
                y: 0.0,
                width: 960.0,
                height: 640.0,
            },
            clip: None,
        };
        let layout = Layout {
            epoch: Epoch(session.0),
            shown: vec![hole],
            ghost: None,
            blur: 0.0,
            gone: Vec::new(),
            held: false,
            stage: None,
        };
        terminals.layout(
            layout,
            &[ViewTerminal {
                view,
                session,
                form: None,
                input: true,
            }],
        );
        frames.recv().expect("the view's first Frame");
        let (start, used) = (Instant::now(), cpu());
        let pieces = hand(&|piece| terminals.output(session, piece));
        for _ in 0..pieces {
            frames.recv().expect("a Frame for every piece");
        }
        let measured = (start.elapsed(), cpu() - used, pieces);
        terminals.release(session);
        measured
    }

    /// 1: a heavy agent's pace.
    fn heavy(terminals: &Terminals, frames: &Receiver<()>) {
        let (bytes, _) = Output::new(SEED, GRID, false).take((HEAVY * PACED.as_secs_f64()) as usize + SMALL);
        let every = Duration::from_secs_f64(SMALL as f64 / HEAVY);
        let (wall, used, count) = fed(terminals, frames, SessionId(1), |output| {
            let start = Instant::now();
            let mut sent = 0;
            for piece in bytes.chunks(SMALL) {
                if start.elapsed() >= PACED {
                    break;
                }
                output(piece.to_vec());
                sent += 1;
                let next = start + every * sent as u32;
                thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            sent
        });
        println!(
            "heavy agent, 311 KB/s in 4 KiB pieces for {:.1} s: CPU {:.2}% of a core, {:.1} Frames/s, {:.0} µs CPU a Frame",
            wall.as_secs_f64(),
            100.0 * used.as_secs_f64() / wall.as_secs_f64(),
            count as f64 / wall.as_secs_f64(),
            1e6 * used.as_secs_f64() / count as f64,
        );
    }

    /// 2 and 3: a flood in pieces of `size`, through the feeder and through
    /// a bare emulator.
    fn flood(
        terminals: &Terminals,
        frames: &Receiver<()>,
        bytes: &[u8],
        size: usize,
        session: SessionId,
    ) {
        let pieces: Vec<Vec<u8>> = bytes.chunks(size).map(<[u8]>::to_vec).collect();
        let (wall, used, count) = fed(terminals, frames, session, |output| {
            let count = pieces.len();
            for piece in pieces {
                output(piece);
            }
            count
        });
        let mb = bytes.len() as f64 / MB;
        println!(
            "flood, {} KiB pieces, feeder: {:.1} MB/s, {:.2} s wall, {:.2} s CPU, {} Frames, {:.1} µs CPU a Frame",
            size >> 10,
            mb / wall.as_secs_f64(),
            wall.as_secs_f64(),
            used.as_secs_f64(),
            count,
            1e6 * used.as_secs_f64() / count as f64,
        );

        let mut screen = VtEmulator::new(setup(GRID, HISTORY, &theme()));
        let (start, before) = (Instant::now(), cpu());
        for piece in bytes.chunks(size) {
            let mut rest = piece;
            while !rest.is_empty() {
                let read = screen.process(rest).unwrap_or(rest.len());
                rest = &rest[read..];
            }
            screen.close_frame();
        }
        black_box(&screen);
        let (bare_wall, bare) = (start.elapsed(), cpu() - before);
        println!(
            "flood, {} KiB pieces, bare emulator: {:.1} MB/s, {:.2} s CPU; the feeder's rest (Frame, hand-over, packing): {:.0}% of its CPU, {:.1} µs a Frame",
            size >> 10,
            mb / bare_wall.as_secs_f64(),
            bare.as_secs_f64(),
            100.0 * (1.0 - bare.as_secs_f64() / used.as_secs_f64()),
            1e6 * (used.as_secs_f64() - bare.as_secs_f64()) / count as f64,
        );
    }

    pub fn run() {
        let (terminals, frames) = terminals();
        heavy(&terminals, &frames);
        let (bytes, _) = Output::new(SEED, GRID, false).take(FLOOD);
        flood(&terminals, &frames, &bytes, SMALL, SessionId(2));
        flood(&terminals, &frames, &bytes, LARGE, SessionId(3));
    }
}
