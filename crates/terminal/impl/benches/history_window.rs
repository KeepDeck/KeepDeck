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
//! (600), how long the feeding, each copy and the ED3 are waited for, and
//! `--settle-secs` (60), how long each phase is waited for to settle;
//! `--rate` (311000), the bytes of output a second each terminal is fed
//! while the latencies and the searches under output are measured,
//! `--probes` (300) a series and `--probe-ms` (25) between two probes;
//! `--search-secs` (120), how long a search or one move of it is waited
//! for, `--nav` (20) moves to the older hit and as many to the newer, and
//! `--ed3` (5) ED3s one every `--ed3-ms` (100) during a search;
//! `--reference` for the reference alone, below, `--latency` for the
//! latencies alone, under output in large pieces, and `--jumps` for the
//! thumb's jumps alone: how many in each stretch of them, with `--jump-cols`
//! (80) the other width they are made at.
//!
//! The reference (`--reference`) is a run of its own: the same terminals,
//! streams and options, filled through the real feeder and settled as
//! always, then each terminal copied whole — before any other output or
//! ED3 — and nothing else measured. The terminals closed, each stream goes
//! again, the same bytes, through a VT alone with the terminal's setup and
//! the history's limit — no window, no disk — one terminal after another.
//! For each terminal it prints the VT's first and live line, its history
//! depth (live less first, in the VT's lines), the lines a copy of its
//! whole buffer takes, the real feeder's copy, the lines that copy lacks,
//! and the real first line derived from them, both ending at the same
//! stream's end. Lines are counted as a copy counts them: soft-wrapped rows
//! one line, the screen in, trailing blank lines out. Its exit is 1 when a
//! reading fails, the real feeder lacks lines or a screen fell, 2 when the
//! fill did not settle, else 0.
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
//! Then, the history full, the latencies are measured under the same load
//! for every window: each terminal fed its own seeded stream at `--rate`,
//! probes go one every `--probe-ms` to each terminal in turn — first text
//! typed into its view, which its PTY, a synthetic shell with echo on,
//! writes back as output; then output handed to it directly. Each probe is a
//! text no line carries, matched with the first Frame of its own view that
//! shows it, as the display is given it on the feeder's thread: the time
//! from the hand-over to that Frame, not to any pixel drawn. p50, p95, p99
//! and the most are printed a series, with the probes skipped (a later one
//! of the view shown first) and timed out (shown after 2 s, or never) told
//! apart and kept out of the percentiles. A series is a full sample only
//! when every planned probe was sent, taken by its terminal and shown in
//! time; else what it has is printed as an incomplete sample, with why, and
//! the run fails.
//!
//! A `kd-latency` line follows each series: the least a piece of the load
//! holds (`piece_bytes`), whether records were accepted within a piece as well
//! (`between`, of `KEEPDECK_BENCH_REPLIES`), the probes sent and shown in
//! time, and, from the first probe's hand-over to one `--probe-ms` after the
//! last one's, how long that was, what the load handed over in it
//! (`fed_bytes`), and how many records were in fact accepted in the middle of
//! a piece (`accepted_between`).
//!
//! The latencies alone (`--latency`) are a run of its own, of one terminal:
//! the fill, settled as always, then both series, and nothing else — no
//! search, copy or ED3. The load is the same stream, handed over in pieces of
//! 64 KiB, as the fill is, where the whole bench's is in 4 KiB: a piece that
//! small is never cut, so only this run tells what `KEEPDECK_BENCH_REPLIES=1`
//! costs an input. Such a run whose input series accepted no record in the
//! middle of a piece compares nothing, and fails: its `--rate` leaves the
//! writes done before the next piece comes. The same `--rate` goes to both
//! values, and is one that `fed_bytes` shows was kept in both.
//!
//! The thumb's jumps (`--jumps 5`) are a run of its own too, of one terminal:
//! the fill, settled as always, then the view's thumb dragged by the pointer
//! through the real feeder, and nothing else. A jump is one move of the
//! pressed thumb to another share of its track, waited for until the first
//! Frame with another top row given after the exact height told the view its
//! place; the next move goes `--probe-ms` after it. A first gesture takes the
//! view from the bottom into the history (`move=first`), then six stretches
//! come, each one gesture: `--jumps` moves (`move=1` and on), and one to the
//! middle with the thumb put back at once (`move=back`), which cancels the
//! count unless it is over by then: `done` and `cancelled` tell which. Two
//! stretches for each kind of `heights`, one at rest (`output=0`) and one
//! while the terminal is fed the load at `--rate` in pieces of 64 KiB
//! (`output=1`); at the default rate that is about five pieces a second, and
//! fast output is asked for (`--rate 10000000`):
//!
//! - `ready`: at the width the history was laid out at, every height known;
//! - `foreign`: the terminal's size frozen and the view alone at `--jump-cols`,
//!   so nothing is laid out at its width and each jump lays out anew the
//!   blocks whose rows their sums do not tell, wide and composed characters
//!   among them, reading a record where memory lacks what that takes;
//! - `resized`: the terminal at `--jump-cols` too, and a column less for the
//!   stretch under output. What memory holds is laid out by the resize itself
//!   and the rest as its records are read, so the first jump of each of the
//!   two finds heights of both kinds, and the later ones mostly ready.
//!
//! A `kd-jump` line follows each jump. `frame_ms` is from the move's
//! hand-over to that Frame given to the display, not drawn: the move's own
//! wait in the inbox is in it and in nothing else told; `-` is a jump with
//! no such Frame. `fed_bytes` is what the load handed over meanwhile. The
//! rest is counted in the feeder until the pass ended, each as a count, its
//! sum and its longest in ms. `portion` is the calls of `count_exact`,
//! those that found a record missing among them. `turn` is all a pass does
//! at one go, a portion and, after the last, the row chosen and the view
//! answered: `turn_longest_ms` is the longest computing with no way in for
//! other work. What else the same message did, a record installed or the
//! pointer read, is not in it. `queue` is the pass's returns through the
//! inbox and its waits there, `need` the records missing and the waits for
//! them. `answer` is the view's answer whole, its row found and its Frame
//! made; when a record is missing for those, they come later and are in
//! `frame_ms` alone.
//!
//! Not measured: how many bodies are unpacked. A portion unpacks one at the
//! most, so `portion` is a bound for the count of the height and not their
//! number; those unpacked to find the row, by its index or once more after
//! its line left the screen, are within `answer` or `frame_ms`, with no number
//! of their own. A jump that gets no place, or none within `--search-secs`, is
//! a fault, and the run fails.
//!
//! Searches go through the real feeder, as the page asks them, each view's
//! answers told apart from another view's and from an earlier Find's. Each
//! terminal's fill carries, a quarter of the depth before its end, a rare
//! mark on a line of its own — on the disk by the time it is searched when
//! that quarter is at least twice the window, else the run fails. Right
//! after the fill, the history quiet, each terminal's rare mark and a
//! frequent query ("the") are found to their full result — the time to the
//! first answer and to the full result: no longer scanning, and standing on
//! a hit when it found any; the rare mark found once and chosen — and the frequent
//! one's hits walked `--nav` times to the older and to the newer, each move
//! timed. A result that is incomplete, refused or ended, a search not taken
//! or not done within `--search-secs`, a rare mark not found exactly once,
//! or a move unanswered or standing still is a fault, and the run fails.
//! The frequent query is found again under output, after the full copy so
//! the copy reads the history as the fill left it. After the ED3 phase, on
//! a history filled once again with a quarter of the depth, a Find of it is
//! interrupted in each terminal: once its pass is heard scanning, `--ed3`
//! ED3s go one every `--ed3-ms`, each closed by a title of its own, so the
//! feeder's order of its titles and the search's answers tells which ED3s
//! came while the pass was active. The bench prints how many were
//! confirmed and how many crossed the pass, and what the pass came to,
//! never called a full result; then a new Find, of its own number, is timed
//! to its full result. No ED3 crossing the pass, one unconfirmed, or a new
//! Find without its full result fails the run. Each search phase has its
//! memory printed as the others.
//!
//! Then each terminal's whole buffer is copied, one after another, to a
//! clipboard of the bench's own, never the system's, which only counts the
//! bytes it got; and every terminal is handed an ED3 at once, closed by a
//! title of its own. Each phase — the fill, the full copy, ED3 — ends once
//! the history files and the live allocations hold still. For each, the
//! bench prints the live allocations (a counting allocator) at its start,
//! at its peak and settled, and the RSS at its start, at its peak as sampled
//! every 10 ms, and settled — beside the process's maximum RSS so far, which
//! is the process's, not the phase's, and replaces none of them. A copy that
//! is not a whole text — refused, unanswered, or other bytes on the
//! clipboard than it said — is printed so and is the terminal's fault, never
//! a full copy.
//!
//! After each phase's memory come `kd-peak` lines: what the live allocations
//! were made of near the phase's peak. The allocator takes a snapshot as they
//! come to a new most, once 1 MiB (`step`) above the last one: the live bytes
//! and, from every terminal, what its window last counted, whole. Only the
//! last snapshot is told, never the most of one part beside another's.
//! `live` is what it was taken at, `behind_peak` how far below the phase's
//! peak: under a step, but for bytes freed again at once or snapshots
//! skipped. `skipped_busy` counts the allocations that found another thread
//! taking one, and `skipped_changing` those that found a terminal telling
//! its facts, each terminal's own under `changing`: the next allocation
//! tries again. `told` is how many of the terminals the snapshot has.
//!
//! Counted by each terminal, `age_ms` before the snapshot: `bodies`, the
//! bytes of the packed and closed bodies in memory, which are those
//! `beyond_window` (`in_flight` and `retained` among them) and those
//! `protected`; `unwritten_blocks`, closed and not on the disk, with their
//! lines; and `held_lines`. A terminal counts as its window decides, not as
//! its output comes, and not at all while a frame is open or its width
//! unsettled: what came or went since is not in its numbers, and a body the
//! same decision let go of still is.
//!
//! Estimated from those: `headers_est`, 24 bytes a line of an unwritten
//! block. What the other lines take, `held_lines` less `unwritten_lines`, is
//! not told: a written block keeps its lines in one of several forms, of
//! other bytes a line each, by what is in them and whether its body is let go
//! of, and no terminal counts which. Two builds are compared by `live` and by
//! the counted numbers.
//!
//! `rest` is `live` less the bodies and that estimate, with its sign: what the
//! written blocks and the open one keep of their lines, the blocks themselves,
//! the screens, caches, files' registry, what the packer works on and the
//! bench, and every error above. It is put down to none of them, and told only
//! when the snapshot has every terminal; while it is large, the parts beside
//! it do not explain the peak. A line of an older build that has a
//! `records_est` took that off its `rest` too: the two are not compared.
//! `packer_bound` is the most the packer's budget lets jobs reserve, no
//! bytes known to be taken, and in no sum.
//!
//! A `bench-window` build also writes one `kd-window-cut` line on the
//! standard error for every trim, make-room and eviction the window policy
//! chose and VT applied, with its reasons and bounds (see `trace_cut` in the
//! feeder's window); the normal depth limit is not one of them, and shows
//! only as the gap between one cut's `first_after` and the next one's
//! `first_before`.
//!
//! Its `kd-write-cycle` lines — one every 512 records written, one at the
//! first cut, and one `at=end` as the terminal closes, cut or not — carry the
//! peak of the bytes waiting outside the window over the terminal's whole
//! life so far, every phase of the bench included: `peak_waiting`, which an
//! eviction by volume goes by once it is over `peak_most`, at `peak_t`, and
//! the same decision's other bytes. `peak_waiting` is `peak_beyond_window`
//! less `peak_in_flight`, the body being written, which waits again if that
//! fails, and less `peak_retained`. Only decisions that weighed the limits
//! count: not the bytes between two decisions, nor those a turn found before
//! it released a body, as it looks at no limit first; those left once it has
//! started the next write are weighed. `peak_overdue` tells
//! whether the lower limit, for bytes that make no progress, held then too.
//!
//! The same lines tell, as sums over the terminal's life so far, how its
//! output was held back for the writing to catch up. `hold_episodes` counts
//! the holds that kept bytes already read in flight, one however many pieces
//! it kept; a hold that found nothing to keep is not one, nor is a sender
//! that waits for the feeder to read. `hold_returned_bytes` is what they gave
//! back as they ended. Of those ended, `hold_full` kept as much as may be in
//! flight at all: a sender with more to send would have waited for the hold
//! itself, though whether one came, and how long it waited, is not measured;
//! and `hold_stalled` were ended by the timer, a second with no body written
//! and let go of. `hold_kept_bytes` is what is kept as the line is told:
//! `at=end`, a hold the closing cut short, counted in `hold_episodes` alone.
//!
//! They tell too why the window's facts were gathered: every gathering is
//! counted under one `cause_` field, by all that asked for it since the one
//! before, and the eight add up to `facts`. `cause_answer`: a record written
//! was accepted, whatever else asked. Else, at the budget's wake of a write,
//! `cause_wake` with nothing else asking, `cause_wake_joined` with something.
//! Else, a write was started while nothing was overdue, in a turn after which
//! the facts were asked for anyway: `cause_start_release` by the release of a
//! body in that same turn alone, `cause_start_joined` by anything more. Such
//! a start asks for none itself, nor does the release it follows, so these
//! two and `cause_start`, a start with nothing else asking, stay 0: a build
//! where one did counts them there. Else `cause_release`, a release alone
//! with no write started after it, and `cause_other`, the rest, a
//! write started while overdue and the output's interval passed among them.
//! Nothing else asked for those of `cause_wake` at once, but something may
//! have changed since the last decision, and waited for the output's interval.
//!
//! `wake_again` counts the wakes that gathered nothing and are in none of
//! those fields: the write was taken again as it was decided on, as nothing
//! that decision went by had changed. `wake_again_ms` is what those turns
//! took, whole: the protected tail found anew and the body's take, admitted
//! or not, which `facts_ms` leaves out of a turn that gathers.
//!
//! Until each terminal's first cut it writes `kd-budget` lines there too: how
//! long the budget the terminals share stood each way, in ms, as sums from
//! `from` to `to` and, under `step_`, since the line before (see
//! `tell_budget` there). Every moment is under one standing: `nobody` waits;
//! or the queue's head is held back by the `slots`, all taken, by a `large`
//! job that passes only alone, or by the `bytes` — both with a slot free
//! that no request may take; or the head fits, and its answer to its wake is
//! waited for — `woken_more` while the request after it fits beside it and is
//! woken as well, `woken_only` while it does not, or there is none. Both are
//! the time answers take: every request that fits is woken, so neither tells
//! of places idle behind another's wake, as `woken_more` did while the budget
//! woke one at a time. `entries`, `events` and `wakes` are counts, never time.
//! The first line `at=first-cut` closes the window before any cut.
//!
//! Two `kd-worker` lines on the standard output tell what the one worker all
//! terminals share was busy with, before any search, copy, ED3 or close:
//! `over=fill`, from just before the first output is handed over to its last
//! being read, and `over=fill+settle`, from the same start until the history
//! holds still. The second holds the first: they are never added up, nor
//! multiplied by the terminals. `window_ms` is the time between the readings;
//! the second's ends with the wait that shows the history still, a second or
//! more with little to do, so `last_change_ms`, from the start to the last
//! change seen, is told beside it. `busy_ms` is the worker's time from
//! each job's leaving the queue to its reply sent, with neither the job's
//! wait nor the worker's own, and the sum of the eight kinds of job:
//! `pack_ms`, `write_ms`, `remove_ms`, `read_ms`, `copy_ms`, `retry_ms`,
//! `close_ms` and `path_ms`, each after its count, `pack` and so on. What
//! follows lies inside those and is not added to them: `write_prepare_ms`
//! and `write_file_ms` are parts of `write_ms`; the free space asked for, the
//! file created, its data written, its closing and its metadata read
//! (`file_free_space_ms` to `file_metadata_ms`) are parts of `write_file_ms`,
//! the rest of which is the accounting, and a terminal's directory made at
//! its first write.
//! `file_remove_ms` is the removing of files itself, mostly in `remove_ms`,
//! but in whichever job it came due. A job under way at a reading is not
//! counted yet, though its parts already done are.
//!
//! `records_removed` counts the records let go of, their files gone:
//! `file_remove` counts every try to remove one, those that failed too.
//!
//! `KEEPDECK_BENCH_REPLIES`, read as the bench runs, compares when a
//! record written is accepted: `0`, or no variable, between two pieces of
//! output, as the app does; `1`, also in the middle of a piece, which is read
//! 16 KiB at a time, so the next write goes out before the rest of the piece
//! is read: after 16, 32 and 48 KiB, not at 64 KiB, where a PTY's piece ends
//! and the bench's has the rest of a line left. Any other value is an error. A
//! `kd-replies` line tells which. It changes nothing else.
//!
//! Only a clean run compares. From the start to the end of that wait, what
//! each terminal reports is heard, after its closing title too: a history
//! that lost lines (`HistoryLost`, which lines past the depth limit are
//! not) stays lost whatever it says after, and a screen that fell stays
//! fallen. Exit 0 when every terminal was fed, every phase settled, and none
//! lost lines, fell, lacks the files it should have, has files whose
//! removal failed or failed its full copy, both latency series are full
//! samples and every search came to its full result; 1 when any of that
//! fails — the reasons are printed, a terminal's, a series' or a search's —
//! or on an error (a terminal not opened, the feeding
//! or the ED3 not read in time); 2 when a phase did not settle in time and
//! nothing else went wrong.
//! The last reading is printed either way. Run by hand; no threshold is
//! checked.

#[path = "support/agent.rs"]
mod agent;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use keepdeck_lifecycle_api::SessionId;
use keepdeck_terminal::domain::clipboard::{Clipboard, Copied, Reply, Text};
use keepdeck_terminal::domain::display::{Drawn, FrameSource, TerminalDisplay};
use keepdeck_terminal::domain::frame::{CellText, CellWidth, Frame};
use keepdeck_terminal::domain::gesture::CssPoint;
use keepdeck_terminal::domain::keys::{Input, Writer};
use keepdeck_terminal::domain::layout::{CssRect, Epoch, Layout, Placed, ViewId, ViewTerminal};
use keepdeck_terminal::domain::metrics::CellMetrics;
use keepdeck_terminal::domain::packing::MAX_RESERVED_BYTES;
use keepdeck_terminal::domain::pointer::{Action, Button, Pointer};
use keepdeck_terminal::domain::search::{Findings, Search, SearchOptions};
use keepdeck_terminal::domain::terminal::{self, FreezeBy, Grid, PtyWriter, WAITS};
use keepdeck_terminal::domain::views::{BAR_ZONE, BLINK};
use keepdeck_terminal::infrastructure::heap_facts::HeapFacts;
use keepdeck_terminal::infrastructure::packer::{HistoryUsage, WorkerCost};
use keepdeck_terminal::infrastructure::terminals::{
    accepted_between, jumps_placed, take_written_between, HistorySetup, JumpCost, Out, Terminals,
    Took, HISTORY_WINDOW_ROWS,
};
use keepdeck_vt::{pack, Fact, Mods, RowId, Toward, VtEmulator};

use agent::{theme, Discard, Output};

#[global_allocator]
static COUNTING: memory::Counting = memory::Counting;

/// What the process takes: its live allocations, counted by the allocator
/// with their peak since a phase began — keepdeck-vt's history bench's
/// counter, peak added, copied as benches of two crates share code only
/// through a crate — and its RSS: now, its peak as sampled, and the
/// process's maximum, which nothing resets. Near the live allocations' peak
/// it keeps what the terminals held ([`Snapshot`]).
mod memory {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::UnsafeCell;
    use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
    use std::sync::Arc;
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use keepdeck_terminal::infrastructure::heap_facts::{self, HeapFacts, Reading, TERMINALS};

    /// The system allocator, counting the bytes allocated and not yet freed,
    /// and the most of them since [`reset_peak`].
    pub struct Counting;

    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static PEAK: AtomicUsize = AtomicUsize::new(0);

    fn added(size: usize) {
        let live = LIVE.fetch_add(size, Relaxed) + size;
        PEAK.fetch_max(live, Relaxed);
        if live >= NEXT.load(Relaxed) {
            snap();
        }
    }

    /// How far above the last snapshot the live allocations come before the
    /// next one.
    pub const STEP: usize = 1 << 20;

    /// The live allocations at which the next snapshot is taken: none before
    /// the first phase.
    static NEXT: AtomicUsize = AtomicUsize::new(usize::MAX);
    /// The allocations since [`reset_peak`] that took none, as another
    /// thread was at it.
    static BUSY: AtomicU64 = AtomicU64::new(0);
    /// Those that took none as a terminal was telling its facts, by its slot.
    static CHANGING: [AtomicU64; TERMINALS] = [const { AtomicU64::new(0) }; TERMINALS];

    /// The live allocations at one moment, and what each terminal had last
    /// told by then, by its slot.
    #[derive(Clone, Copy)]
    pub struct Snapshot {
        pub live: usize,
        /// When, on the terminals' clock.
        pub at_ns: u64,
        pub terminals: [Option<HeapFacts>; TERMINALS],
    }

    /// The last snapshot, for one thread at a time. A flag of its own, not a
    /// `Mutex`, which may allocate as it is first taken.
    struct Kept {
        held: AtomicBool,
        last: UnsafeCell<Option<Snapshot>>,
    }

    // SAFETY: `last` is reached only through a `Holding`, and `held` lets
    // there be one at a time.
    unsafe impl Sync for Kept {}

    static KEPT: Kept = Kept {
        held: AtomicBool::new(false),
        last: UnsafeCell::new(None),
    };

    /// The last snapshot held by this thread, until dropped. Nothing may be
    /// waited for meanwhile.
    struct Holding(());

    impl Holding {
        /// None while another thread holds it. Made only once it is held:
        /// one made for nothing would let go of the other's as it drops.
        fn now() -> Option<Self> {
            KEPT.held
                .compare_exchange(false, true, Acquire, Relaxed)
                .is_ok()
                .then(|| Self(()))
        }

        /// Waits for it: never to be called by the allocator.
        fn wait() -> Self {
            loop {
                if let Some(holding) = Self::now() {
                    return holding;
                }
                thread::yield_now();
            }
        }

        fn last(&self) -> Option<Snapshot> {
            // SAFETY: this thread alone holds `KEPT`.
            unsafe { *KEPT.last.get() }
        }

        fn keep(&mut self, snapshot: Option<Snapshot>) {
            // SAFETY: this thread alone holds `KEPT`.
            unsafe { *KEPT.last.get() = snapshot }
        }
    }

    impl Drop for Holding {
        fn drop(&mut self) {
            KEPT.held.store(false, Release);
        }
    }

    /// A snapshot taken in the last one's place, unless another thread is at
    /// it or a terminal is telling its facts: then the last one stays, and
    /// the next allocation tries. In the allocator: nothing here allocates,
    /// waits or panics.
    #[cold]
    fn snap() {
        let Some(mut holding) = Holding::now() else {
            BUSY.fetch_add(1, Relaxed);
            return;
        };
        // Read anew: another thread may have just taken one at more, and a
        // phase begun meanwhile counts from less.
        let live = live();
        if live < NEXT.load(Relaxed) {
            return;
        }
        let mut terminals = [None; TERMINALS];
        for (at, (held, changing)) in terminals.iter_mut().zip(&CHANGING).enumerate() {
            match heap_facts::read(at) {
                Reading::Nothing => {}
                Reading::Told(facts) => *held = Some(facts),
                Reading::Changing => {
                    changing.fetch_add(1, Relaxed);
                    return;
                }
            }
        }
        holding.keep(Some(Snapshot {
            live,
            at_ns: heap_facts::now_ns(),
            terminals,
        }));
        NEXT.store(live.saturating_add(STEP), Relaxed);
    }

    /// The last snapshot since [`reset_peak`], and the allocations that would
    /// have taken one and did not.
    pub struct NearPeak {
        pub snapshot: Option<Snapshot>,
        pub busy: u64,
        /// By the slot of the terminal that was telling its facts.
        pub changing: [u64; TERMINALS],
    }

    pub fn near_peak() -> NearPeak {
        let snapshot = Holding::wait().last();
        NearPeak {
            snapshot,
            busy: BUSY.load(Relaxed),
            changing: std::array::from_fn(|at| CHANGING[at].load(Relaxed)),
        }
    }

    // SAFETY: every call goes to the system allocator as it came; the
    // counters only add and take away the sizes of what it gave and got back.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let at = System.alloc(layout);
            if !at.is_null() {
                added(layout.size());
            }
            at
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let at = System.alloc_zeroed(layout);
            if !at.is_null() {
                added(layout.size());
            }
            at
        }

        unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
            System.dealloc(at, layout);
            LIVE.fetch_sub(layout.size(), Relaxed);
        }

        unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            let moved = System.realloc(at, layout, size);
            if !moved.is_null() {
                if size >= layout.size() {
                    added(size - layout.size());
                } else {
                    LIVE.fetch_sub(layout.size() - size, Relaxed);
                }
            }
            moved
        }
    }

    pub fn live() -> usize {
        LIVE.load(Relaxed)
    }

    pub fn peak() -> usize {
        PEAK.load(Relaxed)
    }

    /// The peak starts again from what is live now, and the snapshots with
    /// it: the next allocation takes the first.
    pub fn reset_peak() {
        let mut holding = Holding::wait();
        holding.keep(None);
        BUSY.store(0, Relaxed);
        for changing in &CHANGING {
            changing.store(0, Relaxed);
        }
        let live = live();
        PEAK.store(live, Relaxed);
        NEXT.store(live, Relaxed);
    }

    /// The live allocations and the RSS, read together.
    pub struct Now {
        pub live: usize,
        pub rss: Option<u64>,
    }

    pub fn now() -> Now {
        Now {
            live: live(),
            rss: rss(),
        }
    }

    /// The process's resident set now, in bytes; none where it cannot be
    /// read.
    #[cfg(target_os = "macos")]
    pub fn rss() -> Option<u64> {
        let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::zeroed();
        let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
        // SAFETY: proc_pidinfo writes at most `size` bytes into the buffer,
        // a proc_taskinfo, and says how many it wrote.
        let written = unsafe {
            libc::proc_pidinfo(
                libc::getpid(),
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if written != size {
            return None;
        }
        // SAFETY: written whole above.
        Some(unsafe { info.assume_init() }.pti_resident_size)
    }

    #[cfg(target_os = "linux")]
    pub fn rss() -> Option<u64> {
        let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
        let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
        // SAFETY: sysconf only reads a value.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        u64::try_from(page).ok().map(|page| pages * page)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn rss() -> Option<u64> {
        None
    }

    /// The most the process's resident set has been since it started, in
    /// bytes.
    #[cfg(unix)]
    pub fn max_rss() -> Option<u64> {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        // SAFETY: getrusage writes a rusage into the buffer.
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
            return None;
        }
        // SAFETY: written above.
        let most = u64::try_from(unsafe { usage.assume_init() }.ru_maxrss).ok()?;
        // Bytes on macOS, KiB elsewhere.
        Some(if cfg!(target_os = "macos") { most } else { most * 1024 })
    }

    #[cfg(not(unix))]
    pub fn max_rss() -> Option<u64> {
        None
    }

    /// The RSS read every 10 ms on a thread of its own, the most of it kept.
    pub struct Sampler {
        stop: Arc<AtomicBool>,
        most: Arc<AtomicU64>,
        thread: JoinHandle<bool>,
    }

    impl Sampler {
        pub fn start() -> Self {
            let stop = Arc::new(AtomicBool::new(false));
            let most = Arc::new(AtomicU64::new(0));
            let thread = thread::spawn({
                let (stop, most) = (Arc::clone(&stop), Arc::clone(&most));
                move || {
                    let mut read = false;
                    loop {
                        if let Some(rss) = rss() {
                            most.fetch_max(rss, Relaxed);
                            read = true;
                        }
                        if stop.load(Relaxed) {
                            return read;
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                }
            });
            Self { stop, most, thread }
        }

        /// The most RSS seen; none when it could not be read.
        pub fn stop(self) -> Option<u64> {
            self.stop.store(true, Relaxed);
            let read = self.thread.join().unwrap_or(false);
            read.then(|| self.most.load(Relaxed))
        }
    }
}

/// The stream's seed; terminal `n` is fed from `SEED + n`.
const SEED: u64 = 0x6b65_6570_6465_636b;
/// How much each piece handed to a terminal holds, at least.
const PIECE: usize = 64 << 10;
/// How much each piece of the load beside a measure holds, at least, but for
/// the latencies measured alone.
const SMALL_PIECE: usize = 4 << 10;
/// The title that closes each terminal's stream; no line carries one.
const END: &str = "keepdeck-history-window-end";
/// The title that closes the ED3 each terminal is handed.
const WIPED: &str = "keepdeck-history-window-wiped";
/// The start of the titles closing the ED3s of a series during a search,
/// each followed by its number.
const SERIES: &str = "keepdeck-history-window-series-";
/// How far the live allocations may move and still count as holding still.
const LIVE_SLACK: usize = 256 << 10;
/// How long a copied text may take to reach the clipboard after its answer.
const COPY_LANDING: Duration = Duration::from_secs(5);
const MIB: f64 = (1u64 << 20) as f64;
/// A probe shown later than this, or never, timed out.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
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
    /// Output a terminal is fed a second while the latencies are measured.
    rate: u64,
    probes: u32,
    every: Duration,
    /// How long a search, or one move of it, is waited for.
    search: Duration,
    /// Moves to the older hit, and as many to the newer.
    nav: u32,
    /// ED3s in the series during a search, and the time between two.
    ed3: u32,
    ed3_every: Duration,
    /// Only the reference: the fill, through the real feeder and through a
    /// VT alone, compared.
    reference: bool,
    /// Only the latencies after the fill, the load in pieces of [`PIECE`].
    latency: bool,
    /// Only the thumb's jumps after the fill, this many in each stretch of
    /// them; none of it for 0.
    jumps: u32,
    /// The width they are made at besides the terminals' own.
    jump_cols: u16,
    /// Whether a record written is accepted in the middle of a piece of
    /// output as well.
    replies: bool,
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
        let mut rate = 311_000;
        let mut probes = 300;
        let mut every = 25;
        let mut search: u64 = 120;
        let mut nav: u64 = 20;
        let mut ed3: u64 = 5;
        let mut ed3_every: u64 = 100;
        let mut reference = false;
        let mut latency = false;
        let mut jumps = 0;
        let mut jump_cols = 80;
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
                "--rate" => rate = value("--rate")?,
                "--probes" => probes = value("--probes")?,
                "--probe-ms" => every = value("--probe-ms")?,
                "--search-secs" => search = value("--search-secs")?,
                "--nav" => nav = value("--nav")?,
                "--ed3" => ed3 = value("--ed3")?,
                "--ed3-ms" => ed3_every = value("--ed3-ms")?,
                "--reference" => reference = true,
                "--latency" => latency = true,
                "--jumps" => jumps = value("--jumps")?,
                "--jump-cols" => jump_cols = value("--jump-cols")?,
                "--bench" => {}
                other => return Err(format!("unknown option {other:?}")),
            }
        }
        let cols = u16::try_from(cols).map_err(|_| "--cols is too large".to_string())?;
        let rows = u16::try_from(rows).map_err(|_| "--rows is too large".to_string())?;
        if cols < 20 || rows < 2 || terminals == 0 || history == 0 || every == 0 {
            return Err("--cols ≥ 20, --rows ≥ 2, --terminals ≥ 1, --history ≥ 1, --probe-ms ≥ 1".into());
        }
        if latency && (reference || terminals != 1) {
            return Err("--latency is a run of its own, of one terminal".into());
        }
        let jumps = u32::try_from(jumps).map_err(|_| "--jumps is too large".to_string())?;
        let jump_cols =
            u16::try_from(jump_cols).map_err(|_| "--jump-cols is too large".to_string())?;
        if jumps > 0 {
            if reference || latency || terminals != 1 {
                return Err("--jumps is a run of its own, of one terminal".into());
            }
            if jump_cols <= 20 || [jump_cols, jump_cols - 1].contains(&cols) {
                return Err("--jump-cols > 20, and neither --cols nor one more".into());
            }
        }
        let probes = u32::try_from(probes)
            .ok()
            .filter(|&probes| probes < 1_000_000)
            .ok_or("--probes must be below 1000000")?;
        Ok(Self {
            history,
            lines: lines.unwrap_or(history),
            terminals,
            grid: Grid { cols, rows },
            fill: Duration::from_secs(fill),
            settle: Duration::from_secs(settle),
            rate,
            probes,
            every: Duration::from_millis(every),
            search: Duration::from_secs(search),
            nav: u32::try_from(nav).map_err(|_| "--nav is too large".to_string())?,
            ed3: u32::try_from(ed3).map_err(|_| "--ed3 is too large".to_string())?,
            ed3_every: Duration::from_millis(ed3_every),
            reference,
            latency,
            jumps,
            jump_cols,
            replies: switch("KEEPDECK_BENCH_REPLIES")?.unwrap_or(false),
        })
    }
}

/// What the variable `name` asks for; none where it is not set.
fn switch(name: &str) -> Result<Option<bool>, String> {
    let Some(given) = std::env::var_os(name) else {
        return Ok(None);
    };
    match given.to_str() {
        Some("0") => Ok(Some(false)),
        Some("1") => Ok(Some(true)),
        _ => Err(format!("{name} is 0 or 1, not {given:?}")),
    }
}

/// A title only the bench writes, closing what it handed a terminal.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// The end of its stream.
    End,
    /// The end of the ED3 it was handed.
    Wiped,
    /// The end of one ED3 of a series during a search: each closed by a
    /// title of its own, as a terminal tells a title only when it changes.
    Series,
}

impl Mark {
    fn title(self) -> &'static str {
        match self {
            Mark::End => END,
            Mark::Wiped => WIPED,
            Mark::Series => SERIES,
        }
    }
}

/// What a terminal told the bench.
enum Heard {
    /// Its feeder read everything up to the mark.
    Marked(SessionId, Mark),
    /// Its view's search told what it found.
    Found(SessionId, Findings),
    /// A panic took its screen down.
    Fell(SessionId),
    /// Its history lost lines for want of memory or of room on the disk.
    Lost(SessionId),
}

/// What [`Watch::take`] hands back of what it heard.
enum Taken {
    Mark(SessionId, Mark),
    Found(SessionId, Findings),
}

/// What went wrong with one terminal, as heard and read: kept once heard,
/// whatever it says after.
#[derive(Default)]
struct Faults {
    fell: bool,
    lost: bool,
    /// Why its full copy is not one.
    copy: Option<String>,
}

/// Every terminal's faults, from all it reported so far.
#[derive(Default)]
struct Watch(BTreeMap<u64, Faults>);

impl Watch {
    /// `heard` taken in; a mark or a search's answer handed back.
    fn take(&mut self, heard: Heard) -> Option<Taken> {
        match heard {
            Heard::Marked(session, mark) => return Some(Taken::Mark(session, mark)),
            Heard::Found(session, findings) => return Some(Taken::Found(session, findings)),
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

    fn copy_failed(&mut self, session: SessionId, why: String) {
        self.0.entry(session.0).or_default().copy = Some(why);
    }

    fn copy(&self, session: SessionId) -> Option<&str> {
        self.0.get(&session.0).and_then(|faults| faults.copy.as_deref())
    }
}

/// The clipboard the terminals copy to: the bench's own, never the system's.
/// It keeps only how many bytes each text had, and lets the text go.
struct Copies(Mutex<Sender<usize>>);

impl Clipboard for Copies {
    fn write(&self, text: String) {
        let _ = self.0.lock().map(|tell| tell.send(text.len()));
    }

    fn text(&self, _: Reply) {}

    fn image_file(&self, _: Reply) {}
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

/// Each terminal opened on a PTY that echoes, and shown in a view of its
/// size, side by side.
fn open(
    terminals: &Terminals,
    options: &Options,
    echo: &Sender<(SessionId, Vec<u8>)>,
) -> Result<Vec<SessionId>, String> {
    let sessions: Vec<SessionId> = (1..=options.terminals).map(SessionId).collect();
    for &session in &sessions {
        terminals
            .open(session, options.grid, Box::new(Echo { session, tell: echo.clone() }))
            .map_err(|e| format!("terminal {}: not opened: {e:?}", session.0))?;
    }
    place(terminals, &sessions, options.grid, Epoch(1));
    Ok(sessions)
}

/// Each of `sessions` shown in a view of `grid`, side by side.
fn place(terminals: &Terminals, sessions: &[SessionId], grid: Grid, epoch: Epoch) {
    let width = f64::from(grid.cols) * f64::from(CELL.width) / SCALE;
    let height = f64::from(grid.rows) * f64::from(CELL.height) / SCALE;
    let mut shown = Vec::with_capacity(sessions.len());
    let mut views = Vec::with_capacity(sessions.len());
    for (at, &session) in sessions.iter().enumerate() {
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
            // Every measured view takes the text typed into it.
            input: true,
        });
    }
    terminals.layout(
        Layout {
            epoch,
            shown,
            ghost: None,
            blur: 0.0,
            gone: Vec::new(),
            held: false,
            stage: None,
        },
        &views,
    );
}

/// `session` fed `lines` lines of its stream ([`stream`]): bytes and lines
/// handed over.
fn feed(
    terminals: &Terminals,
    session: SessionId,
    grid: Grid,
    lines: usize,
    rare: Option<usize>,
) -> (usize, usize) {
    stream(session, grid, lines, rare, |piece| terminals.output(session, piece))
}

/// `session`'s stream handed to `hand` piece by piece: `lines` lines — and,
/// once `rare` lines are in, its rare mark on a line of its own — then the
/// closing title. The same for the real feeder and the reference; bytes and
/// lines handed over.
fn stream(
    session: SessionId,
    grid: Grid,
    lines: usize,
    rare: Option<usize>,
    mut hand: impl FnMut(Vec<u8>),
) -> (usize, usize) {
    let mut output = Output::new(SEED + session.0, grid, true);
    let (mut bytes, mut sent) = (0, 0);
    let mut rare = rare;
    while sent < lines {
        if rare.is_some_and(|at| sent >= at) {
            rare = None;
            let mark = format!("{}\r\n", rare_mark(session)).into_bytes();
            bytes += mark.len();
            sent += 1;
            hand(mark);
            continue;
        }
        let (piece, count) = output.take(PIECE);
        bytes += piece.len();
        sent += count;
        hand(piece);
    }
    hand(format!("\x1b]2;{END}\x07").into_bytes());
    (bytes, sent)
}

/// Whether `session` has history files in `usage`.
fn has_files(usage: &HistoryUsage, session: SessionId) -> bool {
    usage
        .sessions
        .iter()
        .any(|row| row.session == session && row.usage.files > 0)
}

/// What the history files take, read until it and the live allocations
/// hold still for [`STILL`] and, when `expected`, each of `sessions` has
/// files — what the terminals report heard all the while: the last reading,
/// when it last moved, and whether it settled within `limit`.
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
    let mut live = memory::live();
    let mut changed = Duration::ZERO;
    loop {
        thread::sleep(POLL);
        watch.drain(heard);
        let now = terminals.history_usage();
        let live_now = memory::live();
        if now != last || live_now.abs_diff(live) > LIVE_SLACK {
            last = now;
            live = live_now;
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

/// Every terminal of `left` read up to `mark`, what they report heard on the
/// way; a fallen one reads no more and is not waited for.
fn marked(
    watch: &mut Watch,
    heard: &Receiver<Heard>,
    sessions: &[SessionId],
    mark: Mark,
    start: Instant,
    limit: Duration,
) -> Result<(), String> {
    let mut left: BTreeSet<u64> = sessions.iter().map(|session| session.0).collect();
    loop {
        left.retain(|&session| !watch.fell(SessionId(session)));
        if left.is_empty() {
            return Ok(());
        }
        match heard.recv_timeout(limit.saturating_sub(start.elapsed())) {
            Ok(heard) => {
                if let Some(Taken::Mark(session, seen)) = watch.take(heard) {
                    if seen == mark {
                        left.remove(&session.0);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                return Err(format!(
                    "terminal(s) {left:?} not read up to {:?} within {} s",
                    mark.title(),
                    limit.as_secs()
                ))
            }
            Err(RecvTimeoutError::Disconnected) => return Err("the terminals closed".into()),
        }
    }
}

/// Each terminal's whole buffer copied, one after another, to the bench's
/// clipboard: each copy's outcome printed, and any that is not a whole text
/// — refused, or handed over in other bytes than the clipboard got — kept
/// as the terminal's fault. Never reported as a full copy.
fn copy_all(
    terminals: &Terminals,
    sessions: &[SessionId],
    copies: &Receiver<usize>,
    watch: &mut Watch,
    limit: Duration,
) {
    for &session in sessions {
        match copy_one(terminals, session, copies, limit) {
            Ok((lines, bytes, took)) => println!(
                "copy, terminal {}: whole text, {lines} lines, {:.1} MB in {:.2} s",
                session.0,
                f64::from(bytes) / MB,
                took.as_secs_f64(),
            ),
            Err(why) => {
                println!("copy, terminal {}: NOT A FULL COPY ({why})", session.0);
                watch.copy_failed(session, why);
            }
        }
    }
}

/// Why `session` is no clean run, if it is not: files are read in what the
/// fill left, stuck ones in any reading.
fn reasons(
    filled: &HistoryUsage,
    last: &HistoryUsage,
    watch: &Watch,
    session: SessionId,
    expected: bool,
) -> Vec<String> {
    let mut reasons = Vec::new();
    if watch.fell(session) {
        reasons.push("its screen fell".to_string());
    }
    if watch.lost(session) {
        reasons.push("its history lost lines".to_string());
    }
    if expected && !has_files(filled, session) {
        reasons.push("no history files, though its lines are well beyond the window".to_string());
    }
    let stuck = [filled, last].iter().any(|usage| {
        usage
            .sessions
            .iter()
            .any(|row| row.session == session && row.usage.stuck > 0)
    });
    if stuck {
        reasons.push("files whose removal failed".to_string());
    }
    if let Some(copy) = watch.copy(session) {
        reasons.push(format!("its full copy failed: {copy}"));
    }
    reasons
}

/// One phase's memory: taken at its start, watched to its settled end.
struct Phase {
    name: &'static str,
    base: memory::Now,
    rss: memory::Sampler,
}

impl Phase {
    /// The base read, the live allocations' peak reset, and RSS sampled from
    /// now on.
    fn start(name: &'static str) -> Self {
        let base = memory::now();
        memory::reset_peak();
        Self {
            name,
            base,
            rss: memory::Sampler::start(),
        }
    }

    /// The phase over, its work done and settled (or not, as `settled`
    /// says): base, peak and settled value of the live allocations and of
    /// the RSS — its peak as sampled — and the process's maximum RSS so far,
    /// which no phase resets. Then what the live allocations were made of
    /// near their peak, by what `sessions` told.
    fn end(self, settled: bool, sessions: &[SessionId]) {
        // Before the peak: it is then no less than what a snapshot was at.
        let near = memory::near_peak();
        let peak = memory::peak();
        let rss_peak = self.rss.stop();
        let after = memory::now();
        let mib = |bytes: Option<u64>| {
            bytes.map_or("unknown".to_string(), |bytes| format!("{:.1} MiB", bytes as f64 / MIB))
        };
        println!(
            "memory, {}{}: live allocations {} at the start, {} at the peak, {} settled; RSS {} at the start, {} at the sampled peak, {} settled; process max RSS {} (since the start)",
            self.name,
            if settled { "" } else { " (NOT settled)" },
            mib(Some(self.base.live as u64)),
            mib(Some(peak as u64)),
            mib(Some(after.live as u64)),
            mib(self.base.rss),
            mib(rss_peak),
            mib(after.rss),
            mib(memory::max_rss()),
        );
        tell_near_peak(self.name, peak, &near, sessions);
    }
}

/// What a line of a block not on the disk yet takes beside its body: its
/// `LineHeader` in keepdeck-vt.
const UNWRITTEN_LINE: u64 = 24;

/// What a terminal's facts come to: its bodies as it counted them, and the
/// estimate made of its unwritten lines.
struct Parts {
    bodies: u64,
    headers: u64,
}

impl Parts {
    fn of(facts: &HeapFacts) -> Self {
        Self {
            bodies: facts.beyond_window + facts.protected,
            headers: facts.unwritten_lines * UNWRITTEN_LINE,
        }
    }
}

/// The `kd-peak` lines of a phase: its last snapshot below `peak`, all of
/// it from that one snapshot, then each of `sessions` as it had last told.
fn tell_near_peak(phase: &str, peak: usize, near: &memory::NearPeak, sessions: &[SessionId]) {
    let phase = phase.replace(' ', "-");
    let skipped = format!(
        "skipped_busy={} skipped_changing={}",
        near.busy,
        near.changing.iter().sum::<u64>(),
    );
    let Some(snapshot) = &near.snapshot else {
        println!("kd-peak phase={phase} peak={peak} live=- {skipped}");
        return;
    };
    let told: Vec<_> = sessions
        .iter()
        .map(|session| {
            let mut slots = snapshot.terminals.iter().zip(near.changing);
            slots.find_map(|(facts, changing)| {
                let facts = facts.as_ref().filter(|facts| facts.session == session.0)?;
                Some((facts, changing, Parts::of(facts)))
            })
        })
        .collect();
    let heard = told.iter().flatten().count();
    let sum = |part: fn(&Parts) -> u64| -> u64 {
        told.iter().flatten().map(|(_, _, parts)| part(parts)).sum()
    };
    let (bodies, headers) = (sum(|parts| parts.bodies), sum(|parts| parts.headers));
    let rest = if heard == sessions.len() {
        (snapshot.live as i128 - i128::from(bodies + headers)).to_string()
    } else {
        "-".to_string()
    };
    println!(
        "kd-peak phase={phase} t={:.3} peak={peak} live={} behind_peak={} step={} {skipped} terminals={} told={heard} bodies={bodies} headers_est={headers} rest={rest} packer_bound={MAX_RESERVED_BYTES}",
        snapshot.at_ns as f64 / 1e9,
        snapshot.live,
        peak.saturating_sub(snapshot.live),
        memory::STEP,
        sessions.len(),
    );
    for (session, told) in sessions.iter().zip(&told) {
        let Some((facts, changing, parts)) = told else {
            println!("kd-peak-terminal phase={phase} session={} told=false", session.0);
            continue;
        };
        println!(
            "kd-peak-terminal phase={phase} session={} told=true age_ms={:.1} changing={changing} bodies={} beyond_window={} in_flight={} retained={} protected={} unwritten_blocks={} unwritten_lines={} held_lines={} headers_est={}",
            session.0,
            snapshot.at_ns.saturating_sub(facts.at_ns) as f64 / 1e6,
            parts.bodies,
            facts.beyond_window,
            facts.in_flight,
            facts.retained,
            facts.protected,
            facts.unwritten_blocks,
            facts.unwritten_lines,
            facts.held_lines,
            parts.headers,
        );
    }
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

/// Which latency a probe measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Series {
    /// Text typed into a view, written to the PTY, echoed back by it as
    /// output, up to the first Frame of that view that shows it.
    Input,
    /// Output handed to a terminal, up to the first Frame of its view that
    /// shows it.
    Output,
}

impl Series {
    fn letter(self) -> char {
        match self {
            Series::Input => 'I',
            Series::Output => 'O',
        }
    }

    fn name(self) -> &'static str {
        match self {
            Series::Input => "input to its echo's Frame",
            Series::Output => "output to its Frame",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Series::Input => "input",
            Series::Output => "output",
        }
    }
}

/// A probe's text: `@`, the series' letter, its number in six digits, `@`.
/// No line of the stream has an `@`.
fn token(series: Series, n: u32) -> String {
    format!("@{}{n:06}@", series.letter())
}

/// What the latency's scanner hears, in the order it happened.
enum Probe {
    /// Probe `n` of `series` handed to the view's terminal at `at`.
    Sent { view: u64, series: Series, n: u32, at: Instant },
    /// A Frame of `view` given to the display at `at`.
    Shown { view: u64, at: Instant, frame: Arc<Frame> },
    /// No probe comes any more: what is still awaited timed out.
    Over,
}

/// The display the terminals are shown on: their Frames dropped — but,
/// while probes run, each handed to the scanner with the moment the display
/// was given it. That moment is when the feeder handed the Frame over, not
/// when any pixel was drawn: no display draws here.
struct Shown {
    probing: AtomicBool,
    tell: Mutex<Sender<Probe>>,
}

impl TerminalDisplay for Shown {
    fn connect(&self) {}

    fn place(&self, _: Layout) {}

    fn show(&self, view: ViewId, frame: Arc<Frame>, _: FrameSource) {
        if !self.probing.load(Relaxed) {
            return;
        }
        let at = Instant::now();
        let _ = self.tell.lock().map(|tell| tell.send(Probe::Shown { view: view.0, at, frame }));
    }

    fn release(&self, _: ViewId) {}

    fn forget(&self, _: ViewId) {}

    fn drawn(&self, _: ViewId) -> Option<Drawn> {
        None
    }
}

/// A terminal's PTY as a shell with echo on: what is written to it comes
/// back as the terminal's output, through a thread of the bench's, never
/// the writer's (the feeder's) own.
struct Echo {
    session: SessionId,
    tell: Sender<(SessionId, Vec<u8>)>,
}

impl PtyWriter for Echo {
    fn write(&self, bytes: Vec<u8>) {
        let _ = self.tell.send((self.session, bytes));
    }

    /// A size it drops, as the other benches' PTY does.
    fn resize(&self, grid: Grid) {
        Discard.resize(grid);
    }
}

/// The text of `frame`'s lines: a row the next one continues is joined to
/// it, its own cells only, so a probe wrapped over two rows reads whole.
fn frame_text(frame: &Frame, out: &mut String) {
    out.clear();
    for row in &frame.rows {
        let own = row
            .end
            .map_or(row.cells.len(), |end| (end.saturating_sub(row.start)) as usize);
        for cell in row.cells.iter().take(own) {
            match &cell.text {
                CellText::Blank if cell.width == CellWidth::WideTail => {}
                CellText::Blank => out.push(' '),
                CellText::Char(c) => out.push(*c),
                CellText::Cluster(cluster) => out.push_str(cluster),
            }
        }
        if row.end.is_none() {
            out.push('\n');
        }
    }
}

/// The probes `text` shows.
fn tokens(text: &str) -> impl Iterator<Item = (Series, u32)> + '_ {
    text.match_indices('@').filter_map(move |(at, _)| {
        let probe = text.get(at + 1..at + 9).filter(|probe| probe.is_ascii())?;
        let series = match probe.as_bytes()[0] {
            b'I' => Series::Input,
            b'O' => Series::Output,
            _ => return None,
        };
        if !probe.ends_with('@') {
            return None;
        }
        Some((series, probe[1..7].parse().ok()?))
    })
}

/// One series' tally.
#[derive(Default)]
struct Tally {
    sent: usize,
    /// From each probe's hand-over to the first Frame that showed it.
    seen: Vec<Duration>,
    /// Never shown, while a later probe of its view was.
    skipped: usize,
    /// Shown after [`PROBE_TIMEOUT`], or never by the end.
    timeouts: usize,
}

impl Tally {
    /// The tally printed — what it has, marked incomplete when it is — and
    /// why it is no full sample of `planned` probes, `refused` of them typed
    /// to no terminal: none when every probe was sent and shown in time.
    fn report(&mut self, series: Series, planned: u32, refused: usize) -> Vec<String> {
        let mut why = Vec::new();
        if planned == 0 {
            why.push("no probe planned".to_string());
        }
        if self.sent < planned as usize {
            why.push(format!("only {} of {planned} probes sent", self.sent));
        }
        if refused > 0 {
            why.push(format!("{refused} typed probes found no terminal to take them"));
        }
        if self.skipped > 0 {
            why.push(format!("{} skipped", self.skipped));
        }
        if self.timeouts > 0 {
            why.push(format!("{} timed out", self.timeouts));
        }
        if self.seen.len() < planned as usize && why.is_empty() {
            why.push(format!("only {} of {planned} probes shown", self.seen.len()));
        }
        let spread = percentiles(&mut self.seen);
        println!(
            "latency, {}{}: {} probes, {} shown, {} skipped, {} timed out; {}",
            series.name(),
            if why.is_empty() { "" } else { " (INCOMPLETE SAMPLE)" },
            self.sent,
            self.seen.len(),
            self.skipped,
            self.timeouts,
            spread,
        );
        why
    }
}

/// The scanner: each probe matched with the first Frame of its own view that
/// shows it, until [`Probe::Over`].
fn scan(probes: Receiver<Probe>) -> BTreeMap<Series, Tally> {
    let mut tallies: BTreeMap<Series, Tally> = BTreeMap::new();
    let mut awaited: BTreeMap<(u64, Series, u32), Instant> = BTreeMap::new();
    let mut text = String::new();
    while let Ok(probe) = probes.recv() {
        match probe {
            Probe::Sent { view, series, n, at } => {
                tallies.entry(series).or_default().sent += 1;
                awaited.insert((view, series, n), at);
            }
            Probe::Shown { view, at, frame } => {
                frame_text(&frame, &mut text);
                for (series, n) in tokens(&text) {
                    let Some(sent) = awaited.remove(&(view, series, n)) else {
                        continue;
                    };
                    let tally = tallies.entry(series).or_default();
                    let took = at.saturating_duration_since(sent);
                    if took > PROBE_TIMEOUT {
                        tally.timeouts += 1;
                    } else {
                        tally.seen.push(took);
                    }
                    // The earlier probes of this view that no Frame showed.
                    let passed: Vec<_> = awaited
                        .range((view, series, 0)..(view, series, n))
                        .map(|(key, _)| *key)
                        .collect();
                    tally.skipped += passed.len();
                    for key in passed {
                        awaited.remove(&key);
                    }
                }
            }
            Probe::Over => break,
        }
    }
    for (_, series, _) in awaited.into_keys() {
        tallies.entry(series).or_default().timeouts += 1;
    }
    tallies
}

/// The output every terminal is fed while something is measured, each its own
/// stream: the same whatever the window.
struct Load {
    grid: Grid,
    /// Bytes a second, for each terminal.
    rate: u64,
    /// How much each piece holds, at least.
    piece: usize,
    /// The bytes handed over so far, to all of them.
    fed: AtomicU64,
    stop: AtomicBool,
}

impl Load {
    fn new(options: &Options, piece: usize) -> Self {
        Self {
            grid: options.grid,
            rate: options.rate,
            piece,
            fed: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        }
    }
}

/// `session` fed its stream as `load` says, until it stops.
fn background(terminals: &Terminals, session: SessionId, load: &Load) {
    if load.rate == 0 {
        return;
    }
    let mut output = Output::new(SEED + 1_000 + session.0, load.grid, true);
    let start = Instant::now();
    let mut sent = 0u64;
    while !load.stop.load(Relaxed) {
        let (piece, _) = output.take(load.piece);
        let len = piece.len() as u64;
        sent += len;
        terminals.output(session, piece);
        load.fed.fetch_add(len, Relaxed);
        let due = start + Duration::from_secs_f64(sent as f64 / load.rate as f64);
        thread::sleep(due.saturating_duration_since(Instant::now()));
    }
}

/// `probes` of `series`, one every `every`, each to the next terminal in
/// turn, each told to the scanner just before it is handed over.
fn probe(
    terminals: &Terminals,
    sessions: &[SessionId],
    series: Series,
    probes: u32,
    every: Duration,
    tell: &Sender<Probe>,
) -> usize {
    let mut refused = 0;
    let start = Instant::now();
    for n in 0..probes {
        let session = sessions[n as usize % sessions.len()];
        let text = token(series, n);
        let at = Instant::now();
        let _ = tell.send(Probe::Sent { view: session.0, series, n, at });
        match series {
            Series::Input => {
                let input = Input::Text {
                    text: format!("{text} "),
                    submit: false,
                    by: Writer::Person,
                    view: Some(ViewId(session.0)),
                };
                if terminals.input(session, input) != Took::Taken {
                    refused += 1;
                }
            }
            Series::Output => terminals.output(session, format!("{text}\r\n").into_bytes()),
        }
        let due = start + every * (n + 1);
        thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    refused
}

/// What went on while one series' probes were handed over.
struct Stretch {
    /// The typed probes no terminal took.
    refused: usize,
    lasted: Duration,
    /// The load's bytes handed over.
    fed: u64,
    /// The records accepted in the middle of a piece of output.
    accepted: u64,
}

/// Both latency series under the background load: input first, then
/// output, each awaited [`PROBE_TIMEOUT`] after its last probe. Why they
/// are no full sample — every planned probe sent, taken and shown in time
/// — if they are not, or, measured alone for records accepted within a piece,
/// why they tell nothing of it.
fn latencies(
    terminals: &Terminals,
    sessions: &[SessionId],
    shown: &Shown,
    echoes: Receiver<(SessionId, Vec<u8>)>,
    options: &Options,
) -> Vec<String> {
    let (tell, probes) = mpsc::channel();
    let load = Load::new(options, if options.latency { PIECE } else { SMALL_PIECE });
    *shown.tell.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = tell.clone();
    shown.probing.store(true, Relaxed);
    let (tallies, stretches) = thread::scope(|scope| {
        let scanner = scope.spawn(move || scan(probes));
        let load = &load;
        // The receiver moves to the echo's thread: it is not shared.
        scope.spawn(move || {
            while !load.stop.load(Relaxed) {
                if let Ok((session, bytes)) = echoes.recv_timeout(Duration::from_millis(50)) {
                    terminals.output(session, bytes);
                }
            }
        });
        for &session in sessions {
            scope.spawn(move || background(terminals, session, load));
        }
        let stretches = [Series::Input, Series::Output].map(|series| {
            let (start, fed, accepted) =
                (Instant::now(), load.fed.load(Relaxed), accepted_between());
            let refused = probe(terminals, sessions, series, options.probes, options.every, &tell);
            let stretch = Stretch {
                refused,
                lasted: start.elapsed(),
                fed: load.fed.load(Relaxed) - fed,
                accepted: accepted_between() - accepted,
            };
            thread::sleep(PROBE_TIMEOUT);
            (series, stretch)
        });
        load.stop.store(true, Relaxed);
        let _ = tell.send(Probe::Over);
        (scanner.join(), stretches)
    });
    shown.probing.store(false, Relaxed);
    println!(
        "latency under {:.0} KB/s of output a terminal, {} probes a series, one every {} ms (Frames timed as handed to the display, not drawn):",
        options.rate as f64 / 1e3,
        options.probes,
        options.every.as_millis(),
    );
    let mut why = Vec::new();
    let mut tallies = tallies.unwrap_or_else(|_| {
        why.push("the scanner failed: no probe was matched".to_string());
        BTreeMap::new()
    });
    for (series, stretch) in stretches {
        let tally = tallies.entry(series).or_default();
        for reason in tally.report(series, options.probes, stretch.refused) {
            why.push(format!("{}: {reason}", series.name()));
        }
        println!(
            "kd-latency series={} piece_bytes={} between={} probes={} shown={} lasted_ms={:.1} fed_bytes={} accepted_between={}",
            series.key(),
            load.piece,
            u8::from(options.replies),
            tally.sent,
            tally.seen.len(),
            stretch.lasted.as_secs_f64() * 1e3,
            stretch.fed,
            stretch.accepted,
        );
        let compared = options.latency && options.replies && series == Series::Input;
        if compared && stretch.accepted == 0 {
            why.push(format!(
                "{}: no record accepted in the middle of a piece, nothing to compare",
                series.name()
            ));
        }
    }
    why
}

/// The shares of its track the thumb is moved to in turn, no two in a row
/// alike; where the first gesture leaves it, near the end, so that output
/// evicts the view's rows late; and where it is on its way to as it is put
/// back.
const SHARES: [f64; 5] = [0.5, 0.25, 0.75, 0.35, 0.65];
const FIRST_SHARE: f64 = 0.9;
const BACK_SHARE: f64 = 0.45;

/// How often a jump's end is looked for between two Frames.
const GLANCE: Duration = Duration::from_millis(1);

fn locked<T>(kept: &Mutex<T>) -> MutexGuard<'_, T> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A Frame of the view as the display was given it.
struct Given {
    at: Instant,
    /// The places the exact height had told by then.
    placed: u64,
    top: RowId,
    cols: u16,
    /// The screen's revision it was made at.
    revision: u64,
}

/// The display the thumb is dragged on, of one view. It draws nothing: the
/// Frame given last stands for the one on screen, which a press is read on.
#[derive(Default)]
struct Screen {
    last: Mutex<Option<Drawn>>,
    /// Where each Frame is told of, once the jumps begin.
    tell: Mutex<Option<Sender<Given>>>,
}

impl Screen {
    fn last(&self) -> Result<Drawn, String> {
        locked(&self.last)
            .clone()
            .ok_or("the view has no Frame".to_string())
    }
}

impl TerminalDisplay for Screen {
    fn connect(&self) {}

    fn place(&self, _: Layout) {}

    fn show(&self, _: ViewId, frame: Arc<Frame>, source: FrameSource) {
        let at = Instant::now();
        let given = frame.rows.first().map(|row| Given {
            at,
            placed: jumps_placed(),
            top: row.id,
            cols: source.cols,
            revision: source.revision,
        });
        *locked(&self.last) = Some(Drawn { frame, source });
        if let (Some(given), Some(tell)) = (given, locked(&self.tell).as_ref()) {
            let _ = tell.send(given);
        }
    }

    fn release(&self, _: ViewId) {}

    fn forget(&self, _: ViewId) {}

    fn drawn(&self, _: ViewId) -> Option<Drawn> {
        locked(&self.last).clone()
    }
}

/// What is known of the heights the jumps count.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Heights {
    /// The view at the width the history was laid out at.
    Ready,
    /// The view alone at another width, the terminal's size frozen.
    Foreign,
    /// The terminal resized to another width with the view.
    Resized,
}

impl Heights {
    fn key(self) -> &'static str {
        match self {
            Heights::Ready => "ready",
            Heights::Foreign => "foreign",
            Heights::Resized => "resized",
        }
    }
}

/// The thumb as it was pressed: the pointer at `y` along the track, the thumb
/// at `share` of the `span` its top can go.
struct Grip {
    y: f64,
    share: f64,
    span: f64,
    cols: u16,
}

impl Grip {
    /// Where the pointer takes the thumb to `share` of its way.
    fn to(&self, share: f64) -> f64 {
        self.y + (share - self.share) * self.span
    }
}

/// The one view's thumb, and what its terminal and its display tell of it.
struct Dragged<'a> {
    terminals: &'a Terminals,
    session: SessionId,
    screen: &'a Screen,
    given: Receiver<Given>,
    limit: Duration,
}

impl Dragged<'_> {
    /// The left button's `action` over the scrollbar, `y` down the view.
    fn point(&self, action: Action, cols: u16, y: f64) -> Result<(), String> {
        let width = f64::from(cols) * f64::from(CELL.width) / SCALE;
        let pointer = Pointer {
            at: CssPoint {
                x: width - BAR_ZONE / 2.0,
                y,
            },
            button: Button::Left,
            action,
            clicks: 1,
            mods: Mods::default(),
        };
        let input = Input::Pointer {
            view: ViewId(self.session.0),
            pointer,
        };
        match self.terminals.input(self.session, input) {
            Took::Taken => Ok(()),
            _ => Err("no terminal took the pointer".into()),
        }
    }

    /// The thumb pressed at its middle, as the Frame given last has it.
    fn grab(&self) -> Result<Grip, String> {
        let Drawn { frame, source } = self.screen.last()?;
        let thumb = frame.bar.thumb.ok_or("the view has no thumb")?;
        let height = f64::from(source.rows) * f64::from(CELL.height) / SCALE;
        let (top, tall) = (
            f64::from(thumb.top) * height,
            f64::from(thumb.height) * height,
        );
        let span = height - tall;
        if span <= 0.0 {
            return Err("the thumb has no way to go".into());
        }
        let grip = Grip {
            y: top + tall / 2.0,
            share: top / span,
            span,
            cols: source.cols,
        };
        self.point(Action::Down, grip.cols, grip.y)?;
        Ok(grip)
    }

    /// The pressed thumb moved to `share` of its way: how long its Frame took,
    /// none if the view got no place, and what the pass cost.
    fn jump(&self, grip: &Grip, share: f64) -> Result<(Option<Duration>, JumpCost), String> {
        while self.given.try_recv().is_ok() {}
        let from = self.screen.last()?.frame.rows.first().map(|row| row.id);
        let before = jumps_placed();
        let sent = Instant::now();
        self.point(Action::Move, grip.cols, grip.to(share))?;
        let (mut shown, mut cost) = (None, None);
        loop {
            cost = cost.or_else(JumpCost::take);
            if let Some(cost) = cost {
                if shown.is_some() || jumps_placed() == before {
                    return Ok((shown, cost));
                }
            }
            if sent.elapsed() >= self.limit {
                return Err(format!("a jump not over within {} s", self.limit.as_secs()));
            }
            // One still at the old top is no jump's: the place is told, and
            // its row is not read yet.
            match self.given.recv_timeout(GLANCE) {
                Ok(given) => {
                    let jumped = given.placed > before && Some(given.top) != from;
                    if jumped && shown.is_none() {
                        shown = Some(given.at.saturating_duration_since(sent));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err("the display is gone".into()),
            }
        }
    }

    /// The pressed thumb moved on and put back at once: what the pass it began
    /// cost, cancelled or over before the thumb was back.
    fn put_back(&self, grip: &Grip) -> Result<JumpCost, String> {
        let sent = Instant::now();
        self.point(Action::Move, grip.cols, grip.to(BACK_SHARE))?;
        self.point(Action::Move, grip.cols, grip.y)?;
        loop {
            if let Some(cost) = JumpCost::take() {
                return Ok(cost);
            }
            if sent.elapsed() >= self.limit {
                return Err(format!(
                    "a pass not ended within {} s",
                    self.limit.as_secs()
                ));
            }
            thread::sleep(GLANCE);
        }
    }

    /// The view laid at `grid`, and the terminal with it but for
    /// [`Heights::Foreign`], once a Frame shows it so.
    fn lay(&self, heights: Heights, grid: Grid, epoch: Epoch) -> Result<(), String> {
        let before = self.screen.last()?.source.revision;
        while self.given.try_recv().is_ok() {}
        let start = Instant::now();
        let foreign = heights == Heights::Foreign;
        self.terminals.freeze(FreezeBy::Window, foreign);
        place(self.terminals, &[self.session], grid, epoch);
        loop {
            let given = self
                .given
                .recv_timeout(self.limit.saturating_sub(start.elapsed()))
                .map_err(|_| format!("no Frame {} wide came", grid.cols))?;
            if given.cols == grid.cols && (foreign || given.revision != before) {
                return Ok(());
            }
        }
    }
}

/// One stretch of the jumps: what it is told under, and the load beside it.
struct Told<'a> {
    heights: Heights,
    cols: u16,
    load: Option<&'a Load>,
}

impl Told<'_> {
    fn fed(&self) -> u64 {
        self.load.map_or(0, |load| load.fed.load(Relaxed))
    }

    /// The `kd-jump` line of `step`, begun with `fed` bytes of the load handed
    /// over.
    fn say(&self, step: &str, share: f64, shown: Option<Duration>, fed: u64, cost: &JumpCost) {
        println!(
            "kd-jump heights={} cols={} output={} move={step} share={share:.2} frame_ms={} \
             fed_bytes={} {}",
            self.heights.key(),
            self.cols,
            u8::from(self.load.is_some()),
            shown.map_or("-".to_string(), |took| format!(
                "{:.3}",
                took.as_secs_f64() * 1e3
            )),
            self.fed() - fed,
            cost.fields(),
        );
    }

    /// The thumb at `grip` moved to `share`, and that told. A jump with no
    /// place is a fault of `why`.
    fn jump(
        &self,
        dragged: &Dragged<'_>,
        grip: &Grip,
        (step, share): (&str, f64),
        why: &mut Vec<String>,
    ) -> Result<(), String> {
        let fed = self.fed();
        let (shown, cost) = dragged.jump(grip, share)?;
        self.say(step, share, shown, fed, &cost);
        if shown.is_none() {
            why.push(format!(
                "{} move {step}: the view got no place",
                self.heights.key()
            ));
        }
        Ok(())
    }

    /// `--jumps` moves of the thumb at `grip` and one put back.
    fn moves(
        &self,
        dragged: &Dragged<'_>,
        grip: &Grip,
        options: &Options,
        why: &mut Vec<String>,
    ) -> Result<(), String> {
        for (n, share) in (1..=options.jumps).zip(SHARES.into_iter().cycle()) {
            self.jump(dragged, grip, (n.to_string().as_str(), share), why)?;
            thread::sleep(options.every);
        }
        let fed = self.fed();
        let cost = dragged.put_back(grip)?;
        self.say("back", BACK_SHARE, None, fed, &cost);
        Ok(())
    }
}

/// The thumb's jumps of `session`'s view, as the module's top tells them: why
/// any failed. None goes after one that never ends. `still` is false once
/// anything before a stretch did not settle.
fn jumps(
    terminals: &Terminals,
    session: SessionId,
    screen: &Screen,
    watch: &mut Watch,
    heard: &Receiver<Heard>,
    options: &Options,
    still: &mut bool,
) -> Vec<String> {
    let (tell, given) = mpsc::channel();
    *locked(&screen.tell) = Some(tell);
    let dragged = Dragged {
        terminals,
        session,
        screen,
        given,
        limit: options.search,
    };
    let mut why = Vec::new();
    let mut settle = || {
        let (_, _, settled) = settled(terminals, &[session], false, watch, heard, options.settle);
        *still &= settled;
    };
    let ended = (|| {
        let (own, other) = (options.grid.cols, options.jump_cols);
        let grip = dragged.grab()?;
        let first = Told {
            heights: Heights::Ready,
            cols: own,
            load: None,
        };
        first.jump(&dragged, &grip, ("first", FIRST_SHARE), &mut why)?;
        dragged.point(Action::Up, grip.cols, grip.to(FIRST_SHARE))?;
        let mut laid = (Heights::Ready, own);
        let mut epoch = 1;
        for (heights, cols, output) in [
            (Heights::Ready, own, false),
            (Heights::Ready, own, true),
            (Heights::Foreign, other, false),
            (Heights::Foreign, other, true),
            (Heights::Resized, other, false),
            (Heights::Resized, other - 1, true),
        ] {
            if laid != (heights, cols) {
                epoch += 1;
                dragged.lay(
                    heights,
                    Grid {
                        cols,
                        ..options.grid
                    },
                    Epoch(epoch),
                )?;
                laid = (heights, cols);
            }
            // Nothing moves as the thumb is pressed: it is where it is seen.
            settle();
            let grip = dragged.grab()?;
            let load = output.then(|| Load::new(options, PIECE));
            let stretch = Told {
                heights,
                cols,
                load: load.as_ref(),
            };
            thread::scope(|scope| {
                if let Some(load) = &load {
                    scope.spawn(move || background(terminals, session, load));
                    thread::sleep(POLL);
                }
                let moved = stretch.moves(&dragged, &grip, options, &mut why);
                if let Some(load) = &load {
                    load.stop.store(true, Relaxed);
                }
                moved
            })?;
            dragged.point(Action::Up, grip.cols, grip.y)?;
        }
        Ok::<(), String>(())
    })();
    why.extend(ended.err());
    *locked(&screen.tell) = None;
    why
}

/// The query a search finds often: a word of most lines.
const FREQUENT: &str = "the";

/// The rare mark of `session`: one line of its fill alone carries it.
fn rare_mark(session: SessionId) -> String {
    format!("KDRARE{:04}", session.0)
}

/// What a Find came to.
#[derive(Default)]
struct Searched {
    /// From the Find to its first answer, and to its last: no more scanning.
    first: Option<Duration>,
    full: Option<Duration>,
    count: u32,
    current: Option<u32>,
    incomplete: bool,
    /// Answers of an older Find, or of another terminal, set aside.
    stale: usize,
    /// Why it is no full result, if it is not.
    fault: Option<String>,
}

impl Searched {
    fn say(&self, what: &str, session: SessionId) {
        let ms = |at: Option<Duration>| {
            at.map_or("—".to_string(), |at| format!("{:.1} ms", at.as_secs_f64() * 1e3))
        };
        println!(
            "search, terminal {}, {what}: first answer {}, full result {}; {} hits{}{}{}",
            session.0,
            ms(self.first),
            ms(self.full),
            self.count,
            if self.incomplete { ", INCOMPLETE (lines unread or lost)" } else { "" },
            if self.stale > 0 { format!(", {} stale answers set aside", self.stale) } else { String::new() },
            self.fault.as_ref().map_or(String::new(), |fault| format!(" — FAILED: {fault}")),
        );
    }
}

/// The terminals' searches as the bench asks them: the terminals, what they
/// report and who keeps it, and how long an answer is waited for.
struct Searcher<'a> {
    terminals: &'a Terminals,
    watch: &'a mut Watch,
    heard: &'a Receiver<Heard>,
    limit: Duration,
}

impl Searcher<'_> {
    /// `session`'s search asked `search`, and its answers to Find `asked` of
    /// `query` heard until `done` — of whether it scans, its count and the hit
    /// it stands on — says one is the last, or the limit passes: the time to
    /// the first and to the last, and what it said. Answers to another Find,
    /// or of another terminal, are set aside; what the terminals report
    /// besides is kept by the watch.
    fn ask(
        &mut self,
        session: SessionId,
        search: Search,
        asked: u32,
        query: &str,
        done: impl Fn(bool, u32, Option<u32>) -> bool,
    ) -> Searched {
        let (terminals, watch, heard, limit) = (self.terminals, &mut *self.watch, self.heard, self.limit);
        let mut searched = Searched::default();
        let start = Instant::now();
        if terminals.search(session, ViewId(session.0), search) != Took::Taken {
            searched.fault = Some("no terminal took the search".into());
            return searched;
        }
        loop {
            let left = limit.saturating_sub(start.elapsed());
            let heard = match heard.recv_timeout(left) {
                Ok(heard) => heard,
                Err(RecvTimeoutError::Timeout) => {
                    searched.fault = Some(format!("no last answer within {} s", limit.as_secs()));
                    return searched;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    searched.fault = Some("the terminals closed".into());
                    return searched;
                }
            };
            let Some(Taken::Found(from, findings)) = watch.take(heard) else {
                continue;
            };
            if from != session {
                searched.stale += 1;
                continue;
            }
            match findings {
                Findings::Counted { asked: of, query: said, .. } if of == asked && said != query => {
                    searched.fault = Some(format!("an answer to Find {asked} names the query {said:?}"));
                    return searched;
                }
                Findings::Counted { asked: of, count, current, scanning, incomplete, .. } if of == asked => {
                    searched.first.get_or_insert(start.elapsed());
                    searched.count = count;
                    searched.current = current;
                    searched.incomplete = incomplete;
                    if done(scanning, count, current) {
                        searched.full = Some(start.elapsed());
                        if incomplete {
                            searched.fault = Some("the result is incomplete".into());
                        }
                        return searched;
                    }
                }
                Findings::Refused { asked: of, refusal, .. } if of == asked => {
                    searched.fault = Some(format!("refused: {refusal:?}"));
                    return searched;
                }
                Findings::Ended { asked: of } if of == asked => {
                    searched.fault = Some("ended before its result".into());
                    return searched;
                }
                _ => searched.stale += 1,
            }
        }
    }

    /// A Find of `query` in `session`, waited for to its full result.
    fn find(&mut self, session: SessionId, query: &str, asked: u32) -> Searched {
        let search = Search::Find {
            query: query.to_string(),
            options: SearchOptions::default(),
            offered: false,
            asked,
        };
        self.ask(session, search, asked, query, full)
    }

    /// `steps` moves to the older hit, then as many to the newer, in `session`'s
    /// Find `asked` standing on `current` of `count`: each timed to the answer
    /// that tells where it stands. Why they failed, if they did.
    fn navigate(
        &mut self,
        session: SessionId,
        asked: u32,
        query: &str,
        mut current: Option<u32>,
        count: u32,
        steps: u32,
    ) -> Vec<String> {
        let mut faults = Vec::new();
        for (toward, name) in [(Search::Older, "older"), (Search::Newer, "newer")] {
            let mut times = Vec::new();
            let (mut unanswered, mut still) = (0, 0);
            for _ in 0..steps {
                let moved = self.ask(session, toward.clone(), asked, query, |_, _, _| true);
                match moved.full {
                    Some(took) if moved.fault.is_none() => {
                        times.push(took);
                        if count > 1 && moved.current == current {
                            still += 1;
                        }
                        current = moved.current;
                    }
                    _ => unanswered += 1,
                }
            }
            println!(
                "search, terminal {}, to the {name} hit ×{steps}: {} answered, {unanswered} not, {still} did not move; {}",
                session.0,
                times.len(),
                percentiles(&mut times),
            );
            if unanswered > 0 {
                faults.push(format!("{unanswered} moves to the {name} hit unanswered"));
            }
            if still > 0 {
                faults.push(format!("{still} moves to the {name} hit stood still"));
            }
        }
        faults
    }

    /// `count` ED3s in `session`, one every `every`, during a Find of the
    /// frequent query, then a new Find of it to its full result. The series
    /// starts once the Find's pass is heard scanning; each ED3 is closed by
    /// a title, so its turn among the search's answers is the feeder's own
    /// order. An ED3 heard before the pass came to a result crossed it. Why
    /// it does not count, if it does not.
    fn through_wipes(
        &mut self,
        session: SessionId,
        asked: &mut u32,
        count: u32,
        every: Duration,
    ) -> Vec<String> {
        let mut faults = Vec::new();
        *asked += 1;
        let pass = *asked;
        let start = Instant::now();
        let search = Search::Find {
            query: FREQUENT.to_string(),
            options: SearchOptions::default(),
            offered: false,
            asked: pass,
        };
        let terminals = self.terminals;
        if terminals.search(session, ViewId(session.0), search) != Took::Taken {
            return vec!["ED3 series: no terminal took the search".into()];
        }
        // What the pass came to once the series began, and when.
        let mut over: Option<(Duration, String)> = None;
        let (mut confirmed, mut crossed, mut stale) = (0u32, 0u32, 0usize);
        let mut began: Option<Duration> = None;
        let failed = thread::scope(|scope| {
            let mut series = None;
            let failed = loop {
                if began.is_some() && confirmed == count {
                    break None;
                }
                let left = self.limit.saturating_sub(start.elapsed());
                let heard = match self.heard.recv_timeout(left) {
                    Ok(heard) => heard,
                    Err(RecvTimeoutError::Timeout) => {
                        break Some(format!("not over within {} s", self.limit.as_secs()))
                    }
                    Err(RecvTimeoutError::Disconnected) => break Some("the terminals closed".into()),
                };
                match self.watch.take(heard) {
                    Some(Taken::Mark(from, Mark::Series)) if from == session => {
                        confirmed += 1;
                        if over.is_none() {
                            crossed += 1;
                        }
                    }
                    Some(Taken::Found(from, findings)) if from == session => match findings {
                        Findings::Counted { asked: of, query, .. } if of == pass && query != FREQUENT => {
                            break Some(format!("an answer to Find {pass} names the query {query:?}"));
                        }
                        Findings::Counted { asked: of, count: hits, current, scanning, .. } if of == pass => {
                            if began.is_none() {
                                if !scanning {
                                    break Some("the pass was over before it was heard scanning".into());
                                }
                                began = Some(start.elapsed());
                                series = Some(scope.spawn(move || {
                                    for n in 0..count {
                                        let wipe = format!("\x1b[3J\x1b]2;{SERIES}{n}\x07");
                                        terminals.output(session, wipe.into_bytes());
                                        thread::sleep(every);
                                    }
                                }));
                            } else if over.is_none() && full(scanning, hits, current) {
                                let said = format!("came to {hits} hits");
                                over = Some((start.elapsed(), said));
                            }
                        }
                        Findings::Refused { asked: of, refusal, .. } if of == pass => {
                            over.get_or_insert((start.elapsed(), format!("was refused: {refusal:?}")));
                        }
                        Findings::Ended { asked: of } if of == pass => {
                            over.get_or_insert((start.elapsed(), "was ended".into()));
                        }
                        _ => stale += 1,
                    },
                    _ => {}
                }
            };
            match series.map(|series| series.join()) {
                Some(Err(_)) => Some("the series' thread failed".to_string()),
                _ => failed,
            }
        });
        let ms = |at: Duration| format!("{:.1} ms", at.as_secs_f64() * 1e3);
        println!(
            "search, terminal {}, ED3 series during a Find: began {} after the Find; {confirmed} of {count} ED3s confirmed, {crossed} during the active pass; the pass {}{}",
            session.0,
            began.map_or("—".to_string(), ms),
            match &over {
                Some((at, said)) if crossed > 0 => format!("{said} {} after the Find — INTERRUPTED, not a full result", ms(*at)),
                Some((at, said)) => format!("{said} {} after the Find, before any ED3", ms(*at)),
                None => "had no result by the last ED3 — INTERRUPTED".to_string(),
            },
            if stale > 0 { format!(", {stale} stale answers set aside") } else { String::new() },
        );
        if let Some(fault) = failed {
            faults.push(format!("ED3 series: {fault}"));
        }
        if confirmed < count {
            faults.push(format!("ED3 series: only {confirmed} of {count} ED3s confirmed"));
        }
        if crossed == 0 {
            faults.push("ED3 series: no ED3 crossed the active pass, the run does not count".into());
            return faults;
        }
        // A new Find of its own after the last ED3 confirmed: the recovery.
        *asked += 1;
        let again = self.find(session, FREQUENT, *asked);
        again.say("new Find after the last ED3", session);
        if let Some(fault) = again.fault {
            faults.push(format!("new Find after the ED3 series: {fault}"));
        }
        faults
    }
}

/// Whether a Find's answer is its full result: no longer scanning, and
/// standing on a hit when it found any.
fn full(scanning: bool, count: u32, current: Option<u32>) -> bool {
    !scanning && (count == 0 || current.is_some())
}

/// The most of `times` at each share, by nearest rank.
fn percentiles(times: &mut [Duration]) -> String {
    times.sort();
    let at = |share: f64| -> String {
        if times.is_empty() {
            return "—".into();
        }
        let rank = ((share * times.len() as f64).ceil() as usize).clamp(1, times.len());
        format!("{:.2} ms", times[rank - 1].as_secs_f64() * 1e3)
    };
    format!("p50 {}, p95 {}, p99 {}, max {}", at(0.5), at(0.95), at(0.99), at(1.0))
}

/// The searches, the history full and quiet: in each terminal, its rare
/// mark — on the disk by now — and the frequent query to their full
/// results, then the frequent one's hits walked both ways. Why any failed.
fn quiet_searches(
    terminals: &Terminals,
    sessions: &[SessionId],
    watch: &mut Watch,
    heard: &Receiver<Heard>,
    asked: &mut u32,
    options: &Options,
) -> Vec<String> {
    let mut faults = Vec::new();
    let mut searcher = Searcher { terminals, watch, heard, limit: options.search };
    for &session in sessions {
        *asked += 1;
        let rare = searcher.find(session, &rare_mark(session), *asked);
        rare.say("rare mark", session);
        if let Some(fault) = &rare.fault {
            faults.push(format!("terminal {}: rare mark: {fault}", session.0));
        } else if rare.count != 1 || rare.current.is_none() {
            faults.push(format!(
                "terminal {}: rare mark found {} times, {} chosen: not one chosen result",
                session.0,
                rare.count,
                if rare.current.is_some() { "one" } else { "none" },
            ));
        }
        *asked += 1;
        let frequent = searcher.find(session, FREQUENT, *asked);
        frequent.say("frequent query", session);
        match &frequent.fault {
            Some(fault) => faults.push(format!("terminal {}: frequent query: {fault}", session.0)),
            None => {
                let moves = searcher.navigate(
                    session,
                    *asked,
                    FREQUENT,
                    frequent.current,
                    frequent.count,
                    options.nav,
                );
                for fault in moves {
                    faults.push(format!("terminal {}: {fault}", session.0));
                }
            }
        }
        let _ = terminals.search(session, ViewId(session.0), Search::End);
    }
    faults
}

/// The frequent query found in each terminal in turn while every terminal
/// is fed at `--rate`. Why any failed.
fn loaded_searches(
    terminals: &Terminals,
    sessions: &[SessionId],
    watch: &mut Watch,
    heard: &Receiver<Heard>,
    asked: &mut u32,
    options: &Options,
) -> Vec<String> {
    let mut faults = Vec::new();
    let load = Load::new(options, SMALL_PIECE);
    let mut searcher = Searcher { terminals, watch, heard, limit: options.search };
    thread::scope(|scope| {
        let load = &load;
        for &session in sessions {
            scope.spawn(move || background(terminals, session, load));
        }
        for &session in sessions {
            *asked += 1;
            let what = "frequent query under output";
            let searched = searcher.find(session, FREQUENT, *asked);
            searched.say(what, session);
            if let Some(fault) = &searched.fault {
                faults.push(format!("terminal {}: {what}: {fault}", session.0));
            }
            let _ = terminals.search(session, ViewId(session.0), Search::End);
        }
        load.stop.store(true, Relaxed);
    });
    faults
}

/// In each terminal in turn, an ED3 series during a Find of the frequent
/// query and a new Find after it ([`Searcher::through_wipes`]). Why any
/// failed.
fn wiped_searches(
    terminals: &Terminals,
    sessions: &[SessionId],
    watch: &mut Watch,
    heard: &Receiver<Heard>,
    asked: &mut u32,
    options: &Options,
) -> Vec<String> {
    let mut faults = Vec::new();
    let mut searcher = Searcher { terminals, watch, heard, limit: options.search };
    for &session in sessions {
        for fault in searcher.through_wipes(session, asked, options.ed3, options.ed3_every) {
            faults.push(format!("terminal {}: {fault}", session.0));
        }
        let _ = terminals.search(session, ViewId(session.0), Search::End);
    }
    faults
}

/// What a copy of one terminal's whole buffer came to: its lines, its bytes
/// and how long it took, or why it is no whole text.
fn copy_one(
    terminals: &Terminals,
    session: SessionId,
    copies: &Receiver<usize>,
    limit: Duration,
) -> Result<(u32, u32, Duration), String> {
    while copies.try_recv().is_ok() {}
    let (answer, answered) = mpsc::channel();
    let start = Instant::now();
    terminals.copy(session, move |copied| {
        let _ = answer.send(copied);
    });
    let copied = answered
        .recv_timeout(limit)
        .map_err(|_| format!("no answer within {} s", limit.as_secs()))?;
    let took = start.elapsed();
    match copied {
        Copied::Text { lines, bytes } => match copies.recv_timeout(COPY_LANDING) {
            Ok(got) if got == bytes as usize => Ok((lines, bytes, took)),
            Ok(got) => Err(format!("{bytes} bytes said, the clipboard got {got}")),
            Err(_) => Err("the clipboard got no text".into()),
        },
        refused => Err(format!("no whole text: {refused:?}")),
    }
}

/// One terminal's depth as the VT alone keeps it: its first held line and
/// its live one, and the lines a copy of its whole buffer takes.
struct Depth {
    first: u64,
    live: u64,
    copy: u32,
}

/// `session`'s stream, the same the bench feeds it, fed to a VT of its own
/// — the terminal's setup, the history's limit, no window and no disk —
/// each closed block packed as it goes; its depth read as a copy reads it.
/// No text is kept: the copy's is built only to count its lines.
fn reference_depth(session: SessionId, options: &Options, rare_at: usize) -> Result<Depth, String> {
    let mut em = VtEmulator::new(terminal::setup(options.grid, options.history, &theme()));
    stream(session, options.grid, options.lines, Some(rare_at), |piece| {
        let mut rest = &piece[..];
        while !rest.is_empty() {
            let taken = em.process(rest).unwrap_or(rest.len());
            rest = &rest[taken..];
        }
        let _ = em.take_responses();
        let _ = em.take_facts();
        let _ = em.take_changes();
        while let Some(job) = em.take_pack_job() {
            em.install_packed(pack(&job));
        }
    });
    let view = em.view();
    let (first, live) = (view.first(), view.live());
    let mut text = Text::default();
    em.scan(first, Toward::Newer, |_, line| text.push(line));
    let copy = match text.done() {
        Ok(Some(clip)) => clip.lines,
        Ok(None) => 0,
        Err(refused) => return Err(format!("the VT's copy is no whole text: {refused:?}")),
    };
    Ok(Depth { first: first.0, live: live.0, copy })
}

/// The reference, run on its own (`--reference`): each terminal, filled
/// through the real feeder and settled, copied whole; then the same stream
/// through a VT alone, the terminals closed first so it shares neither
/// their memory nor their time. Each terminal's first line and depth both
/// ways, in a copy's lines — soft-wrapped rows one line, the screen in,
/// trailing blank lines out — and the real first line derived from the
/// lines it lacks, both ending at the same stream's end. Whether every
/// reading was taken and the real feeder kept all the VT keeps.
fn reference(
    terminals: &Terminals,
    sessions: &[SessionId],
    copies: &Receiver<usize>,
    watch: &Watch,
    options: &Options,
    rare_at: usize,
) -> bool {
    let real: Vec<Result<(u32, u32, Duration), String>> = sessions
        .iter()
        .map(|&session| copy_one(terminals, session, copies, options.fill))
        .collect();
    terminals.close();
    let mut clean = true;
    for (&session, real) in sessions.iter().zip(real) {
        let start = Instant::now();
        let alone = reference_depth(session, options, rare_at);
        let took = start.elapsed();
        let lost = if watch.lost(session) { ", HistoryLost heard" } else { "" };
        match (alone, real) {
            (Ok(alone), Ok((lines, bytes, _))) => {
                let missing = i64::from(alone.copy) - i64::from(lines);
                println!(
                    "reference, terminal {}: VT alone (in {:.2} s): first line {}, live line {}, history {} lines, copy {} lines; real feeder: copy {lines} lines ({:.1} MB){lost}; missing {missing} lines; real first line (derived) {}",
                    session.0,
                    took.as_secs_f64(),
                    alone.first,
                    alone.live,
                    alone.live - alone.first,
                    alone.copy,
                    f64::from(bytes) / MB,
                    i64::try_from(alone.first).unwrap_or(i64::MAX).saturating_add(missing),
                );
                if missing != 0 {
                    clean = false;
                }
            }
            (alone, real) => {
                clean = false;
                if let Err(why) = &alone {
                    println!("reference, terminal {}: NO VT READING — {why}", session.0);
                }
                if let Err(why) = &real {
                    println!("reference, terminal {}: NO REAL READING — {why}", session.0);
                }
            }
        }
    }
    clean
}

fn run(options: &Options) -> Result<Run, String> {
    let dir = HistoryDir::new()?;
    let (tell, heard) = mpsc::channel();
    let tell = Mutex::new(tell);
    let out = move |session: SessionId, out: Out| {
        let heard = match out {
            Out::Fact(Fact::Title(title)) if title == END => Heard::Marked(session, Mark::End),
            Out::Fact(Fact::Title(title)) if title == WIPED => {
                Heard::Marked(session, Mark::Wiped)
            }
            Out::Fact(Fact::Title(title)) if title.starts_with(SERIES) => {
                Heard::Marked(session, Mark::Series)
            }
            Out::Fell => Heard::Fell(session),
            Out::HistoryLost { lost: true } => Heard::Lost(session),
            Out::Found { findings, .. } => Heard::Found(session, findings),
            _ => return,
        };
        let _ = tell.lock().map(|tell| tell.send(heard));
    };
    let (copied, copies) = mpsc::channel();
    let terminals = Terminals::new_with_history(
        theme(),
        HistorySetup {
            rows: options.history,
            path: Some(dir.0.clone()),
        },
        WAITS,
        BLINK,
        Arc::new(Copies(Mutex::new(copied))),
        |_| Vec::new(),
        out,
    )
    .map_err(|e| format!("the terminals: {e}"))?;
    terminals.set_history_limit(options.history);
    let (unheard, _) = mpsc::channel();
    let shown = Arc::new(Shown {
        probing: AtomicBool::new(false),
        tell: Mutex::new(unheard),
    });
    let screen = Arc::new(Screen::default());
    terminals.attach(if options.jumps > 0 {
        Arc::clone(&screen) as Arc<dyn TerminalDisplay>
    } else {
        Arc::clone(&shown) as Arc<dyn TerminalDisplay>
    });
    terminals.metrics(CELL, SCALE);
    let (echo, echoes) = mpsc::channel();
    let sessions = open(&terminals, options, &echo)?;
    drop(echo);

    println!(
        "window {HISTORY_WINDOW_ROWS} rows (as built); history {} rows; {} terminal(s) of {}×{}; {} lines each, seed {SEED:#x}; history in {}",
        options.history,
        options.terminals,
        options.grid.cols,
        options.grid.rows,
        options.lines,
        dir.0.display(),
    );
    let mut watch = Watch::default();
    let mut still = true;

    // The rare mark goes in a quarter of the history before the fill's end:
    // kept within the depth however its lines wrap, and on the disk when
    // that quarter is at least twice the window.
    let rare_after = (options.history / 4).min(options.lines);
    let rare_at = options.lines - rare_after;
    let rare_on_disk = rare_after >= 2 * HISTORY_WINDOW_ROWS;
    if !rare_on_disk {
        println!(
            "rare mark: only {rare_after} lines after it, less than twice the window: it may not lie on the disk"
        );
    }

    // The fill.
    let phase = Phase::start("fill");
    let idle = WorkerCost::read();
    let start = Instant::now();
    let handed: Result<Vec<(usize, usize)>, String> = thread::scope(|scope| {
        let feeding: Vec<_> = sessions
            .iter()
            .map(|&session| {
                let terminals = &terminals;
                scope.spawn(move || feed(terminals, session, options.grid, options.lines, Some(rare_at)))
            })
            .collect();
        feeding
            .into_iter()
            .map(|feeding| feeding.join().map_err(|_| "a feeding thread panicked".to_string()))
            .collect()
    });
    let handed = handed?;
    marked(&mut watch, &heard, &sessions, Mark::End, start, options.fill)?;
    let fill = start.elapsed();
    let fed = WorkerCost::read();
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
    let (filled, changed, settled_fill) =
        settled(&terminals, &sessions, expected, &mut watch, &heard, options.settle);
    let written = WorkerCost::read();
    watch.drain(&heard);
    still &= settled_fill;
    if settled_fill {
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
    report(&filled);
    phase.end(settled_fill, &sessions);
    println!("kd-worker over=fill {}", fed.fields_since(&idle));
    println!(
        "kd-worker over=fill+settle settled={settled_fill} last_change_ms={:.1} {}",
        (fill + changed).as_secs_f64() * 1e3,
        written.fields_since(&idle),
    );

    // The reference stops here: the fill compared, before any other output
    // or ED3, and nothing else measured.
    if options.reference {
        let alike = reference(&terminals, &sessions, &copies, &watch, options, rare_at);
        drop(terminals);
        drop(dir);
        let fell = sessions.iter().any(|&session| watch.fell(session));
        return Ok(Run::of(alike && !fell, still));
    }

    // The latencies alone stop here too: nothing searched, copied or wiped.
    if options.latency {
        let latency = latencies(&terminals, &sessions, &shown, echoes, options);
        let (last, _, settled_latency) =
            settled(&terminals, &sessions, false, &mut watch, &heard, options.settle);
        watch.drain(&heard);
        let mut clean = said_clean("latency", &latency);
        for &session in &sessions {
            let reasons = reasons(&filled, &last, &watch, session, expected);
            clean &= said_clean(&format!("terminal {}", session.0), &reasons);
        }
        drop(terminals);
        drop(dir);
        return Ok(Run::of(clean, still && settled_latency));
    }

    // So do the thumb's jumps.
    if options.jumps > 0 {
        let session = sessions[0];
        let jumping = jumps(
            &terminals, session, &screen, &mut watch, &heard, options, &mut still,
        );
        let (last, _, settled_jumps) = settled(
            &terminals,
            &sessions,
            false,
            &mut watch,
            &heard,
            options.settle,
        );
        watch.drain(&heard);
        let mut clean = said_clean("jumps", &jumping);
        let reasons = reasons(&filled, &last, &watch, session, expected);
        clean &= said_clean(&format!("terminal {}", session.0), &reasons);
        drop(terminals);
        drop(dir);
        return Ok(Run::of(clean, still && settled_jumps));
    }

    // The searches, the history full and quiet, the rare mark on the disk:
    // before any output pushes it out.
    let mut asked = 0;
    let phase = Phase::start("search");
    let mut searching = quiet_searches(&terminals, &sessions, &mut watch, &heard, &mut asked, options);
    let (_, _, settled_search) =
        settled(&terminals, &sessions, false, &mut watch, &heard, options.settle);
    still &= settled_search;
    phase.end(settled_search, &sessions);
    if !rare_on_disk {
        searching.push("the rare mark was not certainly on the disk".into());
    }

    // The latencies, the history full, under the same load for every window.
    let latency = latencies(&terminals, &sessions, &shown, echoes, options);
    let (_, _, settled_latency) =
        settled(&terminals, &sessions, false, &mut watch, &heard, options.settle);
    watch.drain(&heard);
    still &= settled_latency;

    // A full copy of each terminal, one after another.
    let phase = Phase::start("full copy");
    copy_all(&terminals, &sessions, &copies, &mut watch, options.fill);
    let (_, _, settled_copy) =
        settled(&terminals, &sessions, false, &mut watch, &heard, options.settle);
    still &= settled_copy;
    phase.end(settled_copy, &sessions);

    // The frequent query under output, after the copy, which reads the
    // history as the fill and the latencies left it.
    let phase = Phase::start("search under output");
    searching.extend(loaded_searches(&terminals, &sessions, &mut watch, &heard, &mut asked, options));
    let (_, _, settled_loaded) =
        settled(&terminals, &sessions, false, &mut watch, &heard, options.settle);
    still &= settled_loaded;
    phase.end(settled_loaded, &sessions);

    // ED3 in every terminal at once.
    let phase = Phase::start("ED3");
    let start = Instant::now();
    for &session in &sessions {
        terminals.output(session, format!("\x1b[3J\x1b]2;{WIPED}\x07").into_bytes());
    }
    marked(&mut watch, &heard, &sessions, Mark::Wiped, start, options.fill)?;
    println!("ED3 read by every feeder in {:.2} s", start.elapsed().as_secs_f64());
    let (wiped, _, settled_wipe) =
        settled(&terminals, &sessions, false, &mut watch, &heard, options.settle);
    watch.drain(&heard);
    still &= settled_wipe;
    println!("after ED3:");
    report(&wiped);
    phase.end(settled_wipe, &sessions);

    // An ED3 series during a search, on a history filled again for it — a
    // quarter of the depth, once, never between two ED3s — after the ED3
    // phase, so neither the copy nor that phase loses what it reads.
    let refill = (options.history / 4).max(1);
    let start = Instant::now();
    thread::scope(|scope| {
        for &session in &sessions {
            let terminals = &terminals;
            scope.spawn(move || feed(terminals, session, options.grid, refill, None));
        }
    });
    marked(&mut watch, &heard, &sessions, Mark::End, start, options.fill)?;
    println!("filled again for the ED3 series: {refill} lines a terminal in {:.2} s", start.elapsed().as_secs_f64());
    let phase = Phase::start("search during an ED3 series");
    searching.extend(wiped_searches(&terminals, &sessions, &mut watch, &heard, &mut asked, options));
    let (_, _, settled_series) =
        settled(&terminals, &sessions, false, &mut watch, &heard, options.settle);
    watch.drain(&heard);
    still &= settled_series;
    phase.end(settled_series, &sessions);

    let mut clean = said_clean("latency", &latency);
    clean &= said_clean("search", &searching);
    for &session in &sessions {
        let reasons = reasons(&filled, &wiped, &watch, session, expected);
        clean &= said_clean(&format!("terminal {}", session.0), &reasons);
    }

    for session in sessions {
        terminals.release(session);
    }
    drop(terminals);
    drop(dir);
    Ok(Run::of(clean, still))
}

/// Whether nothing went wrong with `what`; what did, `why`, is printed.
fn said_clean(what: &str, why: &[String]) -> bool {
    if !why.is_empty() {
        println!("{what}: NOT CLEAN — {}", why.join("; "));
    }
    why.is_empty()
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

impl Run {
    /// A run where nothing went wrong if it was `clean`, and every phase
    /// settled if all held `still`.
    fn of(clean: bool, still: bool) -> Self {
        match (clean, still) {
            (false, _) => Run::Faulty,
            (true, true) => Run::Clean,
            (true, false) => Run::Unsettled,
        }
    }
}

fn main() -> ExitCode {
    let options = match Options::read() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("history_window: {error}");
            return ExitCode::FAILURE;
        }
    };
    take_written_between(options.replies);
    println!("kd-replies between={}", u8::from(options.replies));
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
