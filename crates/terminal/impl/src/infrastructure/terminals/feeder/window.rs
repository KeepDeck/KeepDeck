//! The Pane's memory-window integration.
//!
//! The policy itself lives in [`crate::domain::window`]; this module watches a
//! cheap material-change signal, posts at most one non-blocking continuation
//! behind queued input, gathers exact facts at the agreed store width on that
//! turn, and carries out one owner decision before rescheduling only on real
//! progress. Budget and geometry waits pause continuation without rebuilding
//! facts on unrelated frames or packets. Every terminal has it from its open:
//! with no history directory, or before it is ready, nothing is written, and
//! the bodies in memory are held to the policy's limits all the same.

use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use keepdeck_fsm::Next;
use keepdeck_fsm_runtime::Timers;
use keepdeck_vt::{
    LineNo, ProtectedTail, ReadAvailability, ReadKind as VtReadKind, Reserve, WindowAction,
    WindowBoundary, WindowOutcome, WindowSignal, WindowWriteState,
};

use super::{ClearAnswer, Feeder, Flow, Inbound, Step};
use crate::domain::packing::Kind;
use crate::domain::reads;
use crate::domain::spilling::{self, Phase, Stop};
use crate::domain::terminal;
use crate::domain::window as policy;
use crate::domain::window::overload::{self, Overload};
use crate::domain::window::{Backlog, BodyId, Decision, Facts, NoRoom, Room, WriteState};
#[cfg(feature = "bench-window")]
use crate::infrastructure::heap_facts::{HeapFacts, Teller, Unwritten};
use crate::infrastructure::terminals::Cleared;

/// The cuts traced in a bench build ([`Feeder::trace_cut`]): their times
/// count from the first terminal the process opened.
#[cfg(feature = "bench-window")]
mod cut_trace {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::{Arc, LazyLock};
    use std::time::Instant;

    use crate::domain::window::Memory;
    use crate::infrastructure::packer::write_cost;
    use crate::infrastructure::terminals::OUTPUT_IN_FLIGHT;

    pub(super) static START: LazyLock<Instant> = LazyLock::new(Instant::now);

    /// What one terminal's write cycle cost so far, in fixed counters: the
    /// window facts gathered — how often, how long, over how many bodies —
    /// and the records it finished; with the totals of the last line told,
    /// so each line tells its stretch too.
    #[derive(Default)]
    pub(super) struct Cycle {
        pub(super) now: Totals,
        pub(super) told: Totals,
        /// Records finished and accepted.
        pub(super) written: u64,
        /// Whether a cut was told.
        pub(super) cut: bool,
        /// The decision with the most bytes waiting; none before the first.
        pub(super) peak: Option<Peak>,
        pub(super) holds: Holds,
        pub(super) gathers: Gathers,
        /// Writes taken again at the budget's wake with no facts gathered,
        /// and the time those turns took, the take in VT included.
        pub(super) again: u64,
        pub(super) again_ns: u64,
    }

    /// Why the window's facts are to be gathered anew.
    #[derive(Clone, Copy)]
    pub(super) enum Cause {
        /// A record written was accepted.
        Answer,
        /// A body written was let go of by the turn before.
        Release,
        /// A write was started, nothing that waits overdue, in a turn after
        /// which the facts are asked for already: it asks for none itself.
        Start,
        /// Anything else.
        Other,
    }

    /// The causes since the facts were last gathered, and the gatherings
    /// done, each counted once by all the causes it answered: the counts add
    /// up to [`Totals::facts`].
    #[derive(Default)]
    pub(super) struct Gathers {
        answer: bool,
        release: bool,
        start: bool,
        other: bool,
        /// After an answer, whatever else was to be answered: it is owed for
        /// the answer alone.
        pub(super) by_answer: u64,
        /// At the budget's wake, with no other cause.
        pub(super) by_wake: u64,
        /// At the budget's wake, with another cause too.
        pub(super) by_wake_joined: u64,
        /// For a write started, with no other cause: none, as it asks for
        /// no facts.
        pub(super) by_start: u64,
        /// For a write started in the turn that let a body go, with no cause
        /// but those two: none, as such a turn asks for no facts.
        pub(super) by_start_release: u64,
        /// For a write started, with any other cause.
        pub(super) by_start_joined: u64,
        /// For a body let go of, with no other cause.
        pub(super) by_release: u64,
        /// The rest.
        pub(super) by_other: u64,
    }

    impl Gathers {
        pub(super) fn because(&mut self, cause: Cause) {
            match cause {
                Cause::Answer => self.answer = true,
                Cause::Release => self.release = true,
                Cause::Start => self.start = true,
                Cause::Other => self.other = true,
            }
        }

        /// The facts were gathered, by a turn the budget `woke` or not: every
        /// cause so far is answered.
        pub(super) fn gathered(&mut self, woke: bool) {
            let answer = std::mem::take(&mut self.answer);
            let release = std::mem::take(&mut self.release);
            let start = std::mem::take(&mut self.start);
            let other = std::mem::take(&mut self.other);
            let count = if answer {
                &mut self.by_answer
            } else if woke {
                if release || start || other {
                    &mut self.by_wake_joined
                } else {
                    &mut self.by_wake
                }
            } else {
                match (start, release, other) {
                    (true, false, false) => &mut self.by_start,
                    (true, true, false) => &mut self.by_start_release,
                    (true, _, true) => &mut self.by_start_joined,
                    (false, true, false) => &mut self.by_release,
                    (false, _, _) => &mut self.by_other,
                }
            };
            *count += 1;
        }
    }

    /// The holds that kept output back: one lasts from the first bytes read
    /// and not returned until they are, however many pieces and steps come
    /// meanwhile. A hold with no bytes read in it is none.
    #[derive(Default)]
    pub(super) struct Holds {
        keeping: bool,
        pub(super) episodes: u64,
        /// The bytes returned as they ended.
        pub(super) returned: u64,
        /// Of them, those that kept as much as may be in flight at all: a
        /// sender with more to send would have waited for the hold itself.
        /// Whether one came is not known here.
        pub(super) full: u64,
        /// Of them, those ended by the hold's timer, no body let go of.
        pub(super) stalled: u64,
    }

    impl Holds {
        pub(super) fn kept(&mut self) {
            if !std::mem::replace(&mut self.keeping, true) {
                self.episodes += 1;
            }
        }

        /// `read` bytes returned: those of a hold, or of a piece just read
        /// that none kept, which count for nothing.
        pub(super) fn returned(&mut self, read: usize) {
            if std::mem::take(&mut self.keeping) {
                self.returned += read as u64;
                self.full += u64::from(read >= OUTPUT_IN_FLIGHT);
            }
        }
    }

    /// One decision of the window that weighed the waiting bytes: when, what
    /// it counted, and whether the wait for progress was over by then.
    #[derive(Clone, Copy)]
    pub(super) struct Peak {
        pub(super) at: Instant,
        pub(super) memory: Memory,
        pub(super) overdue: bool,
    }

    impl Cycle {
        /// A decision weighed `memory`: kept when more waits in it than in
        /// any before.
        pub(super) fn weighed(&mut self, memory: Memory, overdue: bool) {
            if self.peak.is_none_or(|peak| memory.waiting() > peak.memory.waiting()) {
                self.peak = Some(Peak {
                    at: Instant::now(),
                    memory,
                    overdue,
                });
            }
        }
    }

    #[derive(Clone, Copy, Default)]
    pub(super) struct Totals {
        pub(super) facts: u64,
        pub(super) facts_ns: u64,
        pub(super) bodies: u64,
        pub(super) jobs: u64,
        pub(super) prepare_ns: u64,
        pub(super) file_ns: u64,
    }

    /// How many finished records make one stretch.
    pub(super) const STRETCH: u64 = 512;

    /// How many accepted records make one step of the write's way, told until
    /// the first cut.
    pub(super) const STEP: u64 = 16;

    /// One terminal's write requests on their way, in fixed sums: the one
    /// open now, when the last was answered, and what those done and those
    /// dropped took.
    #[derive(Default)]
    pub(super) struct Passage {
        pub(super) request: Option<Request>,
        /// When the last accepted answer was handled: the pause before the
        /// next request runs from it.
        pub(super) answered: Option<Instant>,
        pub(super) now: Spent,
        pub(super) told: Spent,
        /// Where the worker leaves the time of its answer.
        pub(super) reply: Arc<Reply>,
    }

    /// The request for one body's write, from its first take, across the
    /// attempts it waits through, to its answer.
    #[derive(Clone, Copy)]
    pub(super) struct Request {
        pub(super) target: u64,
        pub(super) began: Instant,
        /// The time its takes spent in VT.
        pub(super) take_ns: u64,
        pub(super) waited: bool,
        /// When its job went to the worker.
        pub(super) issued: Option<Instant>,
    }

    /// The worker's answer to the job in flight: when it was sent, in
    /// nanoseconds from [`START`], and how long the job itself ran.
    #[derive(Default)]
    pub(super) struct Reply {
        at_ns: AtomicU64,
        job_ns: AtomicU64,
    }

    impl Reply {
        /// Called by the reply, on the worker's thread, right after the job.
        pub(super) fn mark(&self) {
            self.at_ns.store(since_start(Instant::now()), Relaxed);
            self.job_ns.store(write_cost::LAST_NS.load(Relaxed), Relaxed);
        }

        pub(super) fn read(&self) -> (u64, u64) {
            (self.at_ns.load(Relaxed), self.job_ns.load(Relaxed))
        }
    }

    pub(super) fn since_start(at: Instant) -> u64 {
        nanos(*START, at)
    }

    pub(super) fn nanos(from: Instant, to: Instant) -> u64 {
        u64::try_from(to.saturating_duration_since(from).as_nanos()).unwrap_or(u64::MAX)
    }

    /// The sums: of the requests done — accepted — by part of their way; the
    /// pauses after them; the requests dropped before an accepted answer;
    /// the worker's packing.
    #[derive(Clone, Copy, Default)]
    pub(super) struct Spent {
        pub(super) done: u64,
        pub(super) waited: u64,
        pub(super) budget_ns: u64,
        pub(super) take_ns: u64,
        pub(super) queue_ns: u64,
        pub(super) worker_ns: u64,
        pub(super) delivery_ns: u64,
        pub(super) handle_ns: u64,
        pub(super) pauses: u64,
        pub(super) pause_ns: u64,
        pub(super) dropped: u64,
        /// Of them, those whose job went to the worker.
        pub(super) dropped_issued: u64,
        pub(super) dropped_ns: u64,
        pub(super) packs: u64,
        pub(super) pack_ns: u64,
    }

    impl Spent {
        /// What came since `told`.
        pub(super) fn since(&self, told: &Spent) -> Spent {
            Spent {
                done: self.done - told.done,
                waited: self.waited - told.waited,
                budget_ns: self.budget_ns - told.budget_ns,
                take_ns: self.take_ns - told.take_ns,
                queue_ns: self.queue_ns - told.queue_ns,
                worker_ns: self.worker_ns - told.worker_ns,
                delivery_ns: self.delivery_ns - told.delivery_ns,
                handle_ns: self.handle_ns - told.handle_ns,
                pauses: self.pauses - told.pauses,
                pause_ns: self.pause_ns - told.pause_ns,
                dropped: self.dropped - told.dropped,
                dropped_issued: self.dropped_issued - told.dropped_issued,
                dropped_ns: self.dropped_ns - told.dropped_ns,
                packs: self.packs - told.packs,
                pack_ns: self.pack_ns - told.pack_ns,
            }
        }
    }
}

/// Displayed history rows protected from memory pressure by the Pane window:
/// 5 000 in every ordinary build, whatever the environment says.
#[cfg(not(feature = "bench-window"))]
pub(crate) const WINDOW_ROWS: usize = 5_000;

/// Displayed history rows protected from memory pressure by the Pane window,
/// as the history window's bench was built to measure: only a build with the
/// `bench-window` feature, never on by default, reads
/// `KEEPDECK_BENCH_WINDOW_ROWS` while it compiles — 2000, 5000 or 10000, and
/// no default, so each measured window is chosen out loud.
#[cfg(feature = "bench-window")]
pub(crate) const WINDOW_ROWS: usize =
    bench_window_rows(option_env!("KEEPDECK_BENCH_WINDOW_ROWS"));

/// The window a bench build was asked for; any other word stops the build.
#[cfg(feature = "bench-window")]
const fn bench_window_rows(chosen: Option<&str>) -> usize {
    let Some(chosen) = chosen else {
        panic!("a `bench-window` build needs KEEPDECK_BENCH_WINDOW_ROWS: 2000, 5000 or 10000");
    };
    if same(chosen, "2000") {
        2_000
    } else if same(chosen, "5000") {
        5_000
    } else if same(chosen, "10000") {
        10_000
    } else {
        panic!("KEEPDECK_BENCH_WINDOW_ROWS must be 2000, 5000 or 10000")
    }
}

#[cfg(feature = "bench-window")]
const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut at = 0;
    while at < a.len() {
        if a[at] != b[at] {
            return false;
        }
        at += 1;
    }
    true
}

/// Fixed coalescing interval for ordinary output growth or depth-limit shift
/// before one Pane's next full window-facts collection. Provisional until
/// the measurements of stage 05 tune it.
pub(super) const WINDOW_OUTPUT_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GeometryWait {
    request: reads::RequestId,
    reserve: Reserve,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WriteWait {
    target: u64,
    first: LineNo,
    tail: ProtectedTail,
    /// Whether the last decision asked for this write and nothing it went by
    /// changed since, so that a new one would ask for the same.
    stands: bool,
}

/// Per-Pane window-policy state that does not belong to either pure machine:
/// coalesced evaluation, pending budget request, geometry wait and bodies
/// skipped after a targeted `NoJob` until facts change.
pub(super) struct WindowDriver {
    dirty: bool,
    wake: bool,
    scheduled: bool,
    frame_deferred: bool,
    width_deferred: bool,
    signal: Option<WindowSignal>,
    output_due: Option<Instant>,
    geometry: Option<GeometryWait>,
    wait: Option<WriteWait>,
    /// What the last facts left to write after the write asked for by them,
    /// until they are to be gathered anew.
    backlog: Option<Backlog>,
    no_job: BTreeSet<u64>,
    next_request: Option<u64>,
    /// The first protected line the last decision went by.
    protected: Option<LineNo>,
    /// How long the window is over its allowance.
    overload: Overload,
    pub(super) timers: Timers<overload::Event>,
    /// The first held line right after this terminal's last cut traced, so
    /// the next one tells what the history's limit took in between.
    #[cfg(feature = "bench-window")]
    traced: Option<LineNo>,
    /// What the write cycle cost so far ([`Feeder::tell_cycle`]).
    #[cfg(feature = "bench-window")]
    cycle: cut_trace::Cycle,
    /// How the write requests passed so far ([`Feeder::tell_passage`]).
    #[cfg(feature = "bench-window")]
    passage: cut_trace::Passage,
    /// Where the bench's allocator reads what the history holds.
    #[cfg(feature = "bench-window")]
    heap: Teller,
}

impl WindowDriver {
    pub(super) fn new() -> Self {
        Self {
            dirty: false,
            wake: false,
            scheduled: false,
            frame_deferred: false,
            width_deferred: false,
            signal: None,
            output_due: None,
            geometry: None,
            wait: None,
            backlog: None,
            no_job: BTreeSet::new(),
            next_request: Some(0),
            protected: None,
            overload: Overload::default(),
            timers: Timers::default(),
            #[cfg(feature = "bench-window")]
            traced: {
                std::sync::LazyLock::force(&cut_trace::START);
                None
            },
            #[cfg(feature = "bench-window")]
            cycle: cut_trace::Cycle::default(),
            #[cfg(feature = "bench-window")]
            passage: cut_trace::Passage::default(),
            #[cfg(feature = "bench-window")]
            heap: Teller::new(*cut_trace::START),
        }
    }

    pub(super) fn continuation_started(&mut self) {
        self.scheduled = false;
    }

    pub(super) fn remember_wait(&mut self, target: u64, first: LineNo, tail: ProtectedTail) {
        self.wait = Some(WriteWait {
            target,
            first,
            tail,
            stands: false,
        });
    }

    /// Something the last decision went by changed, whenever the window is to
    /// look at it: the write that waits is to be decided on anew.
    fn outdated(&mut self) {
        if let Some(wait) = &mut self.wait {
            wait.stands = false;
        }
    }

    /// An action changed what the last decision went by: the write that waits
    /// is to be decided on anew, and the bodies skipped may be tried again.
    fn progressed(&mut self) {
        self.outdated();
        self.no_job.clear();
    }

    pub(super) fn clear_write_wait(&mut self) {
        self.wait = None;
    }

    pub(super) fn no_job(&mut self, target: u64) {
        self.no_job.insert(target);
    }

    /// Whether the terminal's output is held back for the writing to catch
    /// up.
    pub(super) fn holds_output(&self) -> bool {
        self.overload.held()
    }

    /// Output read is kept in flight by the hold.
    #[cfg(feature = "bench-window")]
    pub(super) fn output_kept(&mut self) {
        self.cycle.holds.kept();
    }

    /// `read` bytes leave the flight.
    #[cfg(feature = "bench-window")]
    pub(super) fn output_returned(&mut self, read: usize) {
        self.cycle.holds.returned(read);
    }
}

impl Feeder {
    /// Marks a material fact change: clears targeted NoJob skips and
    /// coalesces one future evaluation behind already queued messages.
    pub(super) fn window_facts_changed(&mut self) {
        self.window.outdated();
        self.window.dirty = true;
        self.window.backlog = None;
        self.window.no_job.clear();
        self.window.output_due = None;
        #[cfg(feature = "bench-window")]
        self.gather_because(cut_trace::Cause::Other);
    }

    /// The facts are to be gathered anew for `cause`, in a bench build only.
    #[cfg(feature = "bench-window")]
    fn gather_because(&mut self, cause: cut_trace::Cause) {
        self.window.cycle.gathers.because(cause);
    }

    /// The facts are to be gathered anew for a record accepted.
    #[cfg(feature = "bench-window")]
    pub(super) fn gather_for_answer(&mut self) {
        self.gather_because(cut_trace::Cause::Answer);
    }

    /// Defers an ordinary output-driven collection to the fixed interval.
    /// The first unprocessed output batch fixes the deadline; later packets
    /// do not move it.
    fn window_output_changed(&mut self, now: Instant) {
        if self.screen.is_some() && self.window.output_due.is_none() {
            self.window.output_due = Some(now + WINDOW_OUTPUT_INTERVAL);
        }
    }

    /// Defers an ordinary fact change (packing install, window redraw/scroll,
    /// ordinary read cancellation or removal result) to the same coalescing
    /// deadline. A full collection already requested, geometry wait or
    /// deferred frame/width wait will cover it instead. A continuation posted
    /// alone will not: a turn taken ahead of it, on a write's answer or wake,
    /// may have looked already, and it then finds nothing to look at.
    pub(super) fn window_delay_changed(&mut self) {
        self.window.outdated();
        if self.screen.is_none()
            || self.window.dirty
            || self.window.geometry.is_some()
            || self.window.frame_deferred
            || self.window.width_deferred
        {
            return;
        }
        self.window_output_changed(Instant::now());
    }

    /// Earliest output-driven collection deadline for the feeder's wait.
    pub(super) fn window_output_deadline(&self) -> Option<Instant> {
        self.window.output_due.filter(|_| self.screen.is_some())
    }

    /// Whether the output-driven deadline has come and is ready to run after
    /// a timeout while the inbox is idle.
    pub(super) fn window_output_is_due(&self) -> bool {
        self.window_output_deadline()
            .is_some_and(|deadline| Instant::now() >= deadline)
    }

    /// Records actual policy progress: an action changed window facts, so
    /// targeted NoJob skips may be retried once on the next bounded turn.
    fn window_progress(&mut self) {
        self.window.progressed();
        self.window.dirty = true;
        self.window.backlog = None;
    }

    /// Posts one non-blocking continuation to the end of this Feeder's inbox.
    /// At most one continuation is outstanding; input and Stop already in the
    /// inbox stay ahead of it.
    fn schedule_window_continue(&mut self) {
        if self.window.scheduled || self.closing.load(Ordering::Relaxed) {
            return;
        }
        if self.inbox.send(Inbound::WindowContinue).is_ok() {
            self.window.scheduled = true;
        }
    }

    /// Cheap scheduling step after one message or timer step: compare the
    /// window material signal, expire the output coalescing deadline, resume
    /// a frame/width-deferred decision once, and post at most one continuation
    /// behind queued input and Stop. Every turn of the window ends here, so
    /// one that decided nothing for the frame, the width or the geometry lets
    /// the output in here: what ends the frame may still be with the sender.
    pub(super) fn window_after_event(&mut self) {
        if self.screen.is_none() {
            self.window.output_due = None;
            self.step_overload(overload::Event::Within);
            return;
        }
        let now = Instant::now();
        let (signal, frame_open, width_wait, geometry) = {
            let screen = self.screen.as_ref().expect("screen checked above");
            (
                screen.window_signal(),
                self.machine.holds() || screen.has_pending_frame(),
                terminal::unsettled(&self.machine),
                self.window.geometry.is_some(),
            )
        };
        if self.window.frame_deferred && !frame_open {
            self.window.frame_deferred = false;
            self.window.dirty = true;
            self.window.output_due = None;
            #[cfg(feature = "bench-window")]
            self.gather_because(cut_trace::Cause::Other);
        }
        if self.window.width_deferred && !width_wait {
            self.window.width_deferred = false;
            self.window.dirty = true;
            self.window.output_due = None;
            #[cfg(feature = "bench-window")]
            self.gather_because(cut_trace::Cause::Other);
        }
        if self.window.output_due.is_some_and(|deadline| now >= deadline) {
            self.window_facts_changed();
        }
        if self.window.signal != Some(signal) {
            let previous = self.window.signal;
            self.window.signal = Some(signal);
            self.window.outdated();
            if geometry {
                // Geometry resolution gathers the latest facts and signals
                // the window itself.
            } else if previous.is_some_and(|earlier| signal.ordinary_change(earlier)) {
                // As in `window_delay_changed`: a continuation posted alone
                // covers nothing.
                if !self.window.dirty
                    && !self.window.frame_deferred
                    && !self.window.width_deferred
                {
                    self.window_output_changed(now);
                }
            } else {
                self.window_facts_changed();
            }
        }
        if geometry || frame_open || width_wait {
            self.step_overload(overload::Event::Hindered);
            return;
        }
        if self.window.dirty {
            self.schedule_window_continue();
        }
    }

    /// `event` told to the overload's machine, its timers armed, and what it
    /// asks carried out; the output it holds no longer is let in.
    pub(super) fn step_overload(&mut self, event: overload::Event) {
        let Next { state, effects } = overload::update(&self.window.overload, event);
        if let Some(state) = state {
            self.window.overload = state;
            self.window.timers.owe(overload::work(&state), Instant::now());
        }
        for effect in effects {
            match effect {
                overload::Effect::Look => self.window_facts_changed(),
            }
        }
        // Bytes still kept with nothing holding them: this step ended their
        // hold.
        #[cfg(feature = "bench-window")]
        if matches!(event, overload::Event::Stalled { .. })
            && self.unreturned > 0
            && !self.window.holds_output()
        {
            self.window.cycle.holds.stalled += 1;
        }
        self.return_credit();
    }

    /// What `facts` tell the overload's machine: whether what waits is over
    /// the allowance, then whether the output is to be held back or let in.
    /// The memory counted of them.
    fn weigh_window(&mut self, facts: &Facts) -> Option<policy::Memory> {
        let memory = facts.memory();
        self.weigh_memory(facts.write, memory, true);
        memory
    }

    /// The same of the bodies' `memory`. Not the `whole` of it, it tells only
    /// that too much waits, never that little does.
    fn weigh_memory(&mut self, write: WriteState, memory: Option<policy::Memory>, whole: bool) {
        match memory {
            Some(memory) if memory.overloaded() => self.step_overload(overload::Event::Over),
            Some(_) if whole => self.step_overload(overload::Event::Within),
            Some(_) | None => {}
        }
        match policy::intake(write, memory) {
            Some(overload::Event::Drained) if !whole => {}
            Some(event) => self.step_overload(event),
            None => {}
        }
    }

    /// The history's block whose last line is `last` keeps a packed body now:
    /// progress on what waits if the block is outside the window. One inside
    /// it waits for nothing yet.
    pub(super) fn window_packed(&mut self, last: LineNo) {
        if self.window.protected.is_some_and(|first| last < first) {
            self.step_overload(overload::Event::Progress);
        }
    }

    /// Clears a geometry wait when its exact read request resolves. A stale
    /// request notification changes nothing.
    pub(super) fn window_read_done(&mut self, request: reads::RequestId) {
        if self
            .window
            .geometry
            .is_some_and(|wait| wait.request == request)
        {
            self.window.geometry = None;
            self.window_facts_changed();
        }
    }

    /// Withdraws any waiting write-budget request and clears the window
    /// machine's waiting choice before a non-write decision, and once the
    /// screen fell.
    pub(super) fn window_wait_clear(&mut self) {
        let had_wait = self.window.wait.take().is_some();
        if had_wait && self.packer.is_waiting(self.sender, Kind::Write) {
            self.packer.withdraw(self.sender, Kind::Write);
        }
        let waiting = matches!(self.spilling.phase(), Phase::WaitingBudget { .. });
        if waiting {
            self.spill_window_choice(None);
        }
        self.window.wake = false;
        if had_wait && !waiting {
            self.spill_window_choice(None);
        }
    }

    /// Selects one exact body, its oldest held line `first`, and starts or
    /// refreshes its write attempt. The waiting request is the body's: for
    /// the same body it keeps its place in the queue while its first line,
    /// tail and estimate are asked again where it waits; only another body
    /// withdraws it before the new request.
    ///
    /// A write started asks for no facts by itself: on those it was decided
    /// on, with its body in flight, the policy has nothing to do but wait.
    /// Overdue it may still have a cut to make, so it looks again. What else
    /// asked for the facts stays asked.
    fn start_window_write(&mut self, target: u64, first: LineNo, tail: ProtectedTail) {
        if self.window.wait.is_some_and(|wait| wait.target != target) {
            self.packer.withdraw(self.sender, Kind::Write);
            self.window.clear_write_wait();
        }
        self.spill_window_choice(Some((target, first, tail)));
        self.window.wake = false;
        match self.spilling.phase() {
            Phase::Active { .. } if self.window.overload.overdue() => {
                self.window_progress();
                #[cfg(feature = "bench-window")]
                self.gather_because(cut_trace::Cause::Other);
            }
            Phase::Active { .. } => {
                self.window.no_job.clear();
                #[cfg(feature = "bench-window")]
                if self.window.dirty {
                    self.gather_because(cut_trace::Cause::Start);
                }
            }
            Phase::Idle if !self.window.no_job.contains(&target) => {
                self.window_progress();
                #[cfg(feature = "bench-window")]
                self.gather_because(cut_trace::Cause::Other);
            }
            _ => {}
        }
    }

    /// Requests geometry for the remaining trimmed head through the shared
    /// read-needs machine and VT read availability. A missing record cancels
    /// the wait without retrying.
    fn request_geometry(&mut self, reserve: Reserve, queue: &mut VecDeque<Step>) {
        if self.window.geometry.is_some() {
            return;
        }
        let availability = match &self.screen {
            Some(screen) => screen.read_availability(reserve, VtReadKind::Geometry),
            None => ReadAvailability::Missing,
        };
        if matches!(
            availability,
            ReadAvailability::Missing | ReadAvailability::Invalid
        ) {
            return;
        }
        let Some(id) = self.window.next_request else {
            return;
        };
        self.window.next_request = id.checked_add(1);
        let request = reads::RequestId(id);
        self.window.geometry = Some(GeometryWait { request, reserve });
        self.queue_read(
            reads::Event::Need {
                source: reads::Source::Window,
                request,
                reserve,
                kind: reads::ReadKind::Geometry,
                priority: reads::Priority::Background,
            },
            queue,
        );
    }

    /// One bounded window-policy evaluation on an internal continuation.
    /// Exact facts are gathered only here, after material facts changed or a
    /// budget wake arrived; one decision is carried out per turn.
    ///
    /// A write the budget woke and the turn did not ask for — the decision
    /// deferred for the frame, the width or the geometry, or another than
    /// the write — gives up its place at the end of the turn: until it
    /// answered, its share of the budget would be kept for it, and behind a
    /// large one, which passes only alone, every other request would wait. The
    /// decision that next asks for the write asks anew, behind those that
    /// wait. A turn no wake came for gives up nothing.
    pub(super) fn settle_window(&mut self, queue: &mut VecDeque<Step>) {
        self.decide_window(queue);
        if self.window.wake {
            self.window_wait_clear();
        }
    }

    /// The turn's one decision on the facts as they stand, carried out.
    fn decide_window(&mut self, queue: &mut VecDeque<Step>) {
        if !self.window.dirty {
            return;
        }
        if self.window.geometry.is_some() || self.screen.is_none() {
            self.window.dirty = false;
            return;
        }
        if terminal::unsettled(&self.machine) {
            self.window.dirty = false;
            self.window.width_deferred = true;
            return;
        }
        if self.machine.holds()
            || self
                .screen
                .as_ref()
                .is_some_and(|screen| screen.has_pending_frame())
        {
            self.window.dirty = false;
            self.window.frame_deferred = true;
            return;
        }
        self.window.dirty = false;
        self.window.frame_deferred = false;
        self.window.width_deferred = false;
        self.window.output_due = None;
        let waiting_budget = matches!(self.spilling.phase(), Phase::WaitingBudget { .. });
        let woke = self.window.wake;
        if woke && self.write_again() {
            return;
        }
        self.window.backlog = None;
        // Before the facts: a pause it ends leaves the write to this turn.
        self.spill_quota_now();
        self.window.outdated();

        let rows = WINDOW_ROWS;
        // The facts gathered are timed from VT's pass, its protected tail
        // included, to the domain's facts made of it.
        #[cfg(feature = "bench-window")]
        let facts_started = Instant::now();
        let mut raw = match &self.screen {
            Some(screen) => screen.window_facts(rows),
            None => return,
        };
        #[cfg(feature = "bench-window")]
        let bodies = raw.bodies.len();
        #[cfg(feature = "bench-window")]
        let mut unwritten = Unwritten::default();
        for body in &mut raw.bodies {
            #[cfg(feature = "bench-window")]
            unwritten.count(body);
            if self.window.no_job.contains(&body.id) {
                body.executable = false;
            }
        }
        let write_unavailable = !self.packer.history_ready()
            || matches!(
                self.spilling.phase(),
                Phase::WaitingReady | Phase::Paused { .. } | Phase::Closed
            );
        if write_unavailable && raw.write == WindowWriteState::Ready {
            raw.write = WindowWriteState::Unavailable;
        }
        let tail = match raw.boundary {
            WindowBoundary::Ready(tail) => Some(tail),
            WindowBoundary::NotReady | WindowBoundary::FrameOpen => None,
        };
        let mut facts = Facts::from_vt(raw);
        #[cfg(feature = "bench-window")]
        {
            let totals = &mut self.window.cycle.now;
            totals.facts += 1;
            totals.facts_ns = totals.facts_ns.saturating_add(
                u64::try_from(facts_started.elapsed().as_nanos()).unwrap_or(u64::MAX),
            );
            totals.bodies += bodies as u64;
            self.window.cycle.gathers.gathered(woke);
        }
        let memory = self.weigh_window(&facts);
        facts.room = self.no_room(memory, tail.and_then(|tail| tail.first()));
        if memory.is_some() {
            self.window.protected = tail.and_then(|tail| tail.first());
        }
        #[cfg(feature = "bench-window")]
        if let Some(memory) = memory {
            self.tell_heap(facts_started, memory, unwritten);
        }
        facts.overdue = self.window.overload.overdue();
        #[cfg(feature = "bench-window")]
        let first_before = self.screen.as_ref().map(|screen| screen.view().first());
        // The spill phase as the cut is decided, before a cut clears the
        // write wait: a budget or readiness wait stays named.
        #[cfg(feature = "bench-window")]
        let phase_before = self.spilling.phase();
        let decision = policy::decide(&facts);
        // A release goes ahead of any look at the limits: the bytes of such a
        // turn were weighed against none.
        #[cfg(feature = "bench-window")]
        if let (Some(memory), false) = (memory, matches!(decision, Decision::Release { .. })) {
            self.window.cycle.weighed(memory, facts.overdue);
        }
        // The write under way by the end of the turn, or waiting for the budget.
        let mut writing = match facts.write {
            WriteState::Busy(body) => Some(body),
            WriteState::Ready | WriteState::Unavailable => None,
        };
        match decision {
            Decision::Wait => self.window_wait_clear(),
            Decision::Release { body, first } => {
                if !waiting_budget {
                    self.window_wait_clear();
                }
                let outcome = match (tail, self.screen.as_mut()) {
                    (Some(tail), Some(screen)) => Some(screen.apply_window(
                        WindowAction::ReleaseBody { made: body.0, first },
                        rows,
                        tail,
                    )),
                    _ => None,
                };
                if matches!(outcome, Some(WindowOutcome::Applied)) {
                    self.step_overload(overload::Event::Released);
                    self.window.progressed();
                    // The facts gathered this turn, less the body released,
                    // are the history's still: the next write is started on
                    // them now rather than a turn later. Anything else the
                    // policy decides on them waits for that turn.
                    facts.released(body);
                    facts.overdue = self.window.overload.overdue();
                    let mut started = false;
                    if let Some((body, first)) = policy::after_release(&facts) {
                        self.window_write(body, first, tail, waiting_budget, woke);
                        started = matches!(self.spilling.phase(), Phase::Active { .. });
                        if started {
                            // What a turn to come would tell the overload and
                            // the output's hold is told now.
                            facts.write = WriteState::Busy(body);
                            writing = Some(body);
                            let _memory = self.weigh_window(&facts);
                            #[cfg(feature = "bench-window")]
                            if let Some(memory) = _memory {
                                let overdue = self.window.overload.overdue();
                                self.window.cycle.weighed(memory, overdue);
                            }
                        }
                    }
                    // With that write out the policy has nothing to do but
                    // wait, unless overdue: its answer asks for the facts.
                    if !started || self.window.overload.overdue() {
                        self.window.dirty = true;
                        #[cfg(feature = "bench-window")]
                        self.gather_because(cut_trace::Cause::Release);
                    }
                }
            }
            Decision::Trim { through, .. } => {
                if !waiting_budget {
                    self.window_wait_clear();
                }
                let outcome = match (tail, self.screen.as_mut()) {
                    (Some(tail), Some(screen)) => {
                        Some(screen.apply_window(WindowAction::Trim { through }, rows, tail))
                    }
                    _ => None,
                };
                if let Some(WindowOutcome::AppliedNeed(need)) = outcome {
                    self.request_geometry(need.reserve, queue);
                }
                #[cfg(feature = "bench-window")]
                self.trace_cut("trim", through, outcome, &facts, first_before, phase_before);
                if let Some(WindowOutcome::Applied | WindowOutcome::AppliedNeed(_)) = outcome {
                    if !self.lost {
                        // The first lines lost: told now, as no output may
                        // come to show the screen.
                        queue.push_back(Step::Terminal(terminal::Event::Limited));
                    }
                    self.window_progress();
                    #[cfg(feature = "bench-window")]
                    self.gather_because(cut_trace::Cause::Other);
                }
            }
            Decision::MakeRoom { through } => {
                let outcome = self.cut_shown(WindowAction::TrimShown { through }, tail, queue);
                #[cfg(feature = "bench-window")]
                self.trace_cut("make-room", through, outcome, &facts, first_before, phase_before);
                if outcome.is_some() {
                    self.spill_event(spilling::Event::MadeRoom);
                }
            }
            Decision::Evict { through } => {
                let _outcome = self.cut_shown(WindowAction::Evict { through }, tail, queue);
                #[cfg(feature = "bench-window")]
                self.trace_cut("evict", through, _outcome, &facts, first_before, phase_before);
            }
            Decision::EndCopy => {
                self.window_wait_clear();
                queue.extend(self.give_up_copy().map(Step::Copies));
            }
            Decision::Write { body, first } => {
                self.window_write(body, first, tail, waiting_budget, woke);
                writing = Some(body);
                let stands = !self.window.dirty
                    && memory.is_some_and(|memory| memory.retained == 0)
                    && matches!(self.spilling.phase(), Phase::WaitingBudget { .. });
                if let Some(wait) = &mut self.window.wait {
                    wait.stands = stands;
                }
            }
        }
        if !self.window.dirty && self.window_writes() {
            self.window.backlog = writing.and_then(|body| facts.backlog(body));
        }
    }

    /// Whether a write is out, or waits for the budget.
    fn window_writes(&self) -> bool {
        matches!(
            self.spilling.phase(),
            Phase::Active { .. } | Phase::WaitingBudget { .. }
        )
    }

    /// A record written was accepted: its body let go of and the next write
    /// asked for by the backlog of the last facts, with none gathered. Whether
    /// it was; if not, the window is to look at them, whatever was done.
    ///
    /// Not once something but the output's ordinary changes came since those
    /// facts, which ends the backlog, nor while a frame or a size waits, or a
    /// copy may hold a body. The protected tail is found anew, and VT checks
    /// it and each body: the first before it lets go, the next as it takes it.
    pub(super) fn write_on(&mut self) -> bool {
        let Some(backlog) = self.window.backlog.take() else {
            return false;
        };
        if terminal::unsettled(&self.machine) || self.machine.holds() || !self.copying.is_empty() {
            return false;
        }
        let Some(screen) = self.screen.as_mut() else {
            return false;
        };
        let Ok(tail) = screen.protected_tail(WINDOW_ROWS) else {
            return false;
        };
        if !backlog.outside(tail) {
            return false;
        }
        let (BodyId(made), first) = backlog.writing();
        let release = WindowAction::ReleaseBody { made, first };
        if screen.apply_window(release, WINDOW_ROWS, tail) != WindowOutcome::Applied {
            return false;
        }
        self.step_overload(overload::Event::Released);
        self.window.progressed();
        let Some(backlog) = backlog.released() else {
            return false;
        };
        let (body, first) = backlog.writing();
        self.start_window_write(body.0, first, tail);
        if self.window.dirty || !self.window_writes() {
            return false;
        }
        let memory = backlog.memory();
        // ED3 can replace bodies without moving the protected tail.
        let stands = self.only_wrote() && self.window.output_due.is_none();
        self.weigh_memory(WriteState::Busy(body), Some(memory), stands && backlog.whole(tail));
        #[cfg(feature = "bench-window")]
        {
            let overdue = self.window.overload.overdue();
            self.window.cycle.weighed(memory, overdue);
        }
        if let Some(wait) = &mut self.window.wait {
            wait.stands = stands;
        }
        self.window.backlog = Some(backlog);
        true
    }

    /// Whether nothing the window's signal tells changed but the write just
    /// done or asked for: known already, that change has no look to come.
    fn only_wrote(&mut self) -> bool {
        let signal = self.screen.as_ref().map(|screen| screen.window_signal());
        let only = signal
            .zip(self.window.signal)
            .is_some_and(|(signal, earlier)| signal.same_but_for_writing(earlier));
        if only {
            self.window.signal = signal;
        }
        only
    }

    /// At the budget's wake, the write that waits taken again as it was
    /// decided on, with no facts gathered: whether it was.
    ///
    /// Only while that decision stands ([`WriteWait::stands`]): the same facts
    /// would have it made again, and tell the overload and the output's hold
    /// the same. A copy takes hold of bodies with no word of it, so none may
    /// be under way; and an overload overdue or a hold that gave way is for
    /// the policy to look at. The protected tail is found anew, and VT checks
    /// it and the body as it takes it. A write it refuses then is decided on
    /// anew in the next turn.
    fn write_again(&mut self) -> bool {
        #[cfg(feature = "bench-window")]
        let started = Instant::now();
        let overload = &self.window.overload;
        if overload.overdue() || overload.gave_way() || !self.copying.is_empty() {
            return false;
        }
        let Some(wait) = self.window.wait.filter(|wait| wait.stands) else {
            return false;
        };
        let screen = self.screen.as_ref();
        let tail = screen.and_then(|screen| screen.protected_tail(WINDOW_ROWS).ok());
        if tail != Some(wait.tail) {
            return false;
        }
        self.start_window_write(wait.target, wait.first, wait.tail);
        if self.window_writes() {
            self.only_wrote();
        } else {
            self.window_facts_changed();
        }
        #[cfg(feature = "bench-window")]
        {
            let cycle = &mut self.window.cycle;
            cycle.again += 1;
            cycle.again_ns += cut_trace::nanos(started, Instant::now());
        }
        true
    }

    /// Carries out the decision to write `body`, its oldest held line
    /// `first`, by the protected tail the facts gave, as the turn found the
    /// write waiting for the budget or not, and woken or not.
    fn window_write(
        &mut self,
        body: BodyId,
        first: LineNo,
        tail: Option<ProtectedTail>,
        waiting_budget: bool,
        woke: bool,
    ) {
        let Some(tail) = tail else {
            self.window_wait_clear();
            self.window.no_job(body.0);
            return;
        };
        // A request unchanged waits for its wake; one for the same body with
        // a new tail is asked again where it waits. The tail goes to the take
        // as the facts gave it, which VT checks is still the current one
        // there.
        if waiting_budget && !woke {
            let same = |wait: &&mut WriteWait| wait.target == body.0 && wait.tail == tail;
            if let Some(wait) = self.window.wait.as_mut().filter(same) {
                // The history's limit may have taken lines of the body.
                wait.first = first;
                return;
            }
        }
        if !waiting_budget {
            self.window_wait_clear();
        }
        self.start_window_write(body.0, first, tail);
    }

    /// Carries out `cut`, which may take blocks a view shows: the views are
    /// shown anew. What it did, if the lines went.
    fn cut_shown(
        &mut self,
        cut: WindowAction,
        tail: Option<ProtectedTail>,
        queue: &mut VecDeque<Step>,
    ) -> Option<WindowOutcome> {
        self.window_wait_clear();
        let (Some(tail), Some(screen)) = (tail, self.screen.as_mut()) else {
            return None;
        };
        let outcome = screen.apply_window(cut, WINDOW_ROWS, tail);
        match outcome {
            WindowOutcome::Applied => {}
            WindowOutcome::AppliedNeed(need) => self.request_geometry(need.reserve, queue),
            WindowOutcome::Deferred | WindowOutcome::Stale => return None,
        }
        queue.push_back(Step::Terminal(terminal::Event::Limited));
        self.window_progress();
        #[cfg(feature = "bench-window")]
        self.gather_because(cut_trace::Cause::Other);
        Some(outcome)
    }

    /// A record of the write cycle finished and accepted, in a bench build
    /// only: every [`cut_trace::STRETCH`] of them, the cycle's cost told.
    #[cfg(feature = "bench-window")]
    pub(super) fn cycle_written(&mut self) {
        self.window.cycle.written += 1;
        if self.window.cycle.written % cut_trace::STRETCH == 0 {
            self.tell_cycle("written");
        }
    }

    /// The records accepted so far.
    #[cfg(feature = "bench-window")]
    pub(super) fn window_written(&self) -> u64 {
        self.window.cycle.written
    }

    /// A take for `target` begins: a request for another body drops the one
    /// open, and a new request ends the pause after the last answer.
    #[cfg(feature = "bench-window")]
    pub(super) fn passage_take(&mut self, target: u64) {
        if self
            .window
            .passage
            .request
            .is_some_and(|request| request.target == target && request.issued.is_none())
        {
            return;
        }
        self.passage_dropped();
        let began = Instant::now();
        let passage = &mut self.window.passage;
        if let Some(answered) = passage.answered.take() {
            passage.now.pauses += 1;
            passage.now.pause_ns += cut_trace::nanos(answered, began);
        }
        passage.request = Some(cut_trace::Request {
            target,
            began,
            take_ns: 0,
            waited: false,
            issued: None,
        });
    }

    /// The take begun at `started` is over; whether it waits for the budget.
    #[cfg(feature = "bench-window")]
    pub(super) fn passage_took(&mut self, started: Instant, waits: bool) {
        if let Some(request) = &mut self.window.passage.request {
            request.take_ns += cut_trace::nanos(started, Instant::now());
            request.waited |= waits;
        }
    }

    /// The open request's job goes to the worker now: what its reply calls,
    /// on the worker's thread, to leave the time of its answer.
    #[cfg(feature = "bench-window")]
    pub(super) fn passage_issued(&mut self) -> impl FnOnce() + Send + 'static {
        if let Some(request) = &mut self.window.passage.request {
            request.issued = Some(Instant::now());
        }
        let reply = std::sync::Arc::clone(&self.window.passage.reply);
        move || reply.mark()
    }

    /// The open request ends without an accepted answer: it is counted
    /// apart, none of its parts added to those done.
    #[cfg(feature = "bench-window")]
    pub(super) fn passage_dropped(&mut self) {
        let passage = &mut self.window.passage;
        if let Some(request) = passage.request.take() {
            passage.now.dropped += 1;
            passage.now.dropped_issued += u64::from(request.issued.is_some());
            passage.now.dropped_ns += cut_trace::nanos(request.began, Instant::now());
        }
    }

    /// The request's wait for the budget is withdrawn: one not yet with the
    /// worker is dropped.
    #[cfg(feature = "bench-window")]
    pub(super) fn passage_withdrawn(&mut self) {
        if self
            .window
            .passage
            .request
            .is_some_and(|request| request.issued.is_none())
        {
            self.passage_dropped();
        }
    }

    /// The worker's answer, its handling begun at `handled`, is handled:
    /// accepted, the request's parts are added to those done; else it is
    /// dropped. Every [`cut_trace::STEP`] accepted records before the first
    /// cut, the way is told.
    #[cfg(feature = "bench-window")]
    pub(super) fn passage_answered(&mut self, handled: Instant, accepted: bool) {
        let issued = self.window.passage.request.and_then(|request| request.issued);
        if issued.is_none() {
            return;
        }
        if !accepted {
            self.passage_dropped();
            return;
        }
        let end = Instant::now();
        let passage = &mut self.window.passage;
        let Some(request) = passage.request.take() else {
            return;
        };
        let issued = issued.expect("checked above");
        let (reply_ns, job_ns) = passage.reply.read();
        let issued_ns = cut_trace::since_start(issued);
        let spent = &mut passage.now;
        spent.done += 1;
        spent.waited += u64::from(request.waited);
        spent.budget_ns += cut_trace::nanos(request.began, issued).saturating_sub(request.take_ns);
        spent.take_ns += request.take_ns;
        spent.queue_ns += reply_ns.saturating_sub(issued_ns).saturating_sub(job_ns);
        spent.worker_ns += job_ns;
        spent.delivery_ns += cut_trace::since_start(handled).saturating_sub(reply_ns);
        spent.handle_ns += cut_trace::nanos(handled, end);
        passage.answered = Some(end);
        if !self.window.cycle.cut && self.window.cycle.written % cut_trace::STEP == 0 {
            self.tell_passage("written");
            self.tell_budget("written");
        }
    }

    /// One `kd-budget` line on the standard error: why this terminal tells
    /// it, then how long the budget all terminals share stood each way —
    /// from its first event at `from` to `to`, and from the last such line,
    /// whichever terminal's, at `step_from` to `to` — on the clock of `t`, in
    /// s. The time is the budget's, counted once: lines of several terminals
    /// are never added up, but their steps, which follow one another, may be.
    #[cfg(feature = "bench-window")]
    fn tell_budget(&self, why: &str) {
        let Some(reading) = self.packer.budget_reading() else {
            return;
        };
        let at = |at: Instant| cut_trace::since_start(at) as f64 / 1e9;
        eprintln!(
            "kd-budget t={:.3} session={} generation={} at={why} from={:.3} to={:.3} {} step_from={:.3} {}",
            cut_trace::START.elapsed().as_secs_f64(),
            self.session.0,
            self.sender.generation,
            at(reading.began),
            at(reading.to),
            reading.all.fields(""),
            at(reading.from),
            reading.step.fields("step_"),
        );
    }

    /// One `kd-write-wait` line on the standard error: why it is told, the
    /// records accepted, then the requests done so far and since the last
    /// line — each part of their way summed, in ms, and per request, in µs —
    /// the pauses after their answers, the requests dropped, the worker's
    /// packing, and the request open now.
    #[cfg(feature = "bench-window")]
    fn tell_passage(&mut self, why: &str) {
        use crate::infrastructure::packer::worker_cost;
        let packing = worker_cost::packing();
        let written = self.window.cycle.written;
        let passage = &mut self.window.passage;
        passage.now.packs = packing.calls;
        passage.now.pack_ns = packing.ns;
        let (all, step) = (passage.now, passage.now.since(&passage.told));
        passage.told = passage.now;
        let (open, open_ms) = match passage.request {
            None => ("none", 0.0),
            Some(request) => (
                if request.issued.is_some() { "worker" } else { "budget" },
                request.began.elapsed().as_secs_f64() * 1e3,
            ),
        };
        let ms = |ns: u64| ns as f64 / 1e6;
        let per = |ns: u64, n: u64| if n == 0 { 0.0 } else { ns as f64 / 1e3 / n as f64 };
        eprintln!(
            "kd-write-wait t={:.3} session={} generation={} at={why} written={written} done={} waited={} budget_ms={:.1} take_ms={:.1} queue_ms={:.1} worker_ms={:.1} delivery_ms={:.1} handle_ms={:.1} pauses={} pause_ms={:.1} dropped={} dropped_issued={} dropped_ms={:.1} packs={} pack_ms={:.1} step_done={} step_waited={} step_budget_us={:.1} step_take_us={:.1} step_queue_us={:.1} step_worker_us={:.1} step_delivery_us={:.1} step_handle_us={:.1} step_pauses={} step_pause_us={:.1} step_dropped={} step_dropped_ms={:.1} step_packs={} step_pack_ms={:.1} open={open} open_ms={open_ms:.1}",
            cut_trace::START.elapsed().as_secs_f64(),
            self.session.0,
            self.sender.generation,
            all.done,
            all.waited,
            ms(all.budget_ns),
            ms(all.take_ns),
            ms(all.queue_ns),
            ms(all.worker_ns),
            ms(all.delivery_ns),
            ms(all.handle_ns),
            all.pauses,
            ms(all.pause_ns),
            all.dropped,
            all.dropped_issued,
            ms(all.dropped_ns),
            all.packs,
            ms(all.pack_ns),
            step.done,
            step.waited,
            per(step.budget_ns, step.done),
            per(step.take_ns, step.done),
            per(step.queue_ns, step.done),
            per(step.worker_ns, step.done),
            per(step.delivery_ns, step.done),
            per(step.handle_ns, step.done),
            step.pauses,
            per(step.pause_ns, step.pauses),
            step.dropped,
            ms(step.dropped_ns),
            step.packs,
            ms(step.pack_ns),
        );
    }

    /// One `kd-write-cycle` line on the standard error: why it is told, the
    /// records finished, the window facts gathered — calls, time, bodies they
    /// held — and the worker's spill writes, each so far and since the last
    /// line; the history's held lines now. The worker's time is its own
    /// thread's, never added to the feeder's. Then, under `peak_`, the
    /// decision so far with the most bytes waiting, as it counted them; and
    /// under `hold_`, the holds so far that kept output back, and the bytes
    /// kept now; under `cause_`, the gatherings so far by their cause; and
    /// under `wake_again`, the writes woken that needed none.
    #[cfg(feature = "bench-window")]
    pub(super) fn tell_cycle(&mut self, why: &str) {
        use crate::infrastructure::packer::write_cost;
        use std::sync::atomic::Ordering::Relaxed;
        let cycle = &mut self.window.cycle;
        cycle.now.jobs = write_cost::JOBS.load(Relaxed);
        cycle.now.prepare_ns = write_cost::PREPARE_NS.load(Relaxed);
        cycle.now.file_ns = write_cost::FILE_NS.load(Relaxed);
        let (now, told) = (cycle.now, cycle.told);
        cycle.told = now;
        let written = cycle.written;
        let peak = cycle.peak.map_or("peak_waiting=-".to_string(), |peak| {
            let memory = peak.memory;
            format!(
                "peak_waiting={} peak_most={} peak_t={:.3} peak_overdue={} peak_in_flight={} peak_retained={} peak_beyond_window={} peak_protected={}",
                memory.waiting(),
                memory.most,
                cut_trace::since_start(peak.at) as f64 / 1e9,
                peak.overdue,
                memory.in_flight,
                memory.retained,
                memory.beyond_window,
                memory.protected,
            )
        });
        let holds = format!(
            "hold_episodes={} hold_returned_bytes={} hold_full={} hold_stalled={} hold_kept_bytes={}",
            cycle.holds.episodes,
            cycle.holds.returned,
            cycle.holds.full,
            cycle.holds.stalled,
            self.unreturned,
        );
        let ms = |ns: u64| ns as f64 / 1e6;
        let gathers = &cycle.gathers;
        let causes = format!(
            "cause_answer={} cause_wake={} cause_wake_joined={} cause_start={} \
             cause_start_release={} cause_start_joined={} cause_release={} cause_other={} \
             wake_again={} wake_again_ms={:.1}",
            gathers.by_answer,
            gathers.by_wake,
            gathers.by_wake_joined,
            gathers.by_start,
            gathers.by_start_release,
            gathers.by_start_joined,
            gathers.by_release,
            gathers.by_other,
            cycle.again,
            ms(cycle.again_ns),
        );
        let per = |ns: u64, n: u64| if n == 0 { 0.0 } else { ns as f64 / 1e3 / n as f64 };
        let (facts, facts_ns, bodies) =
            (now.facts - told.facts, now.facts_ns - told.facts_ns, now.bodies - told.bodies);
        let (jobs, prepare_ns, file_ns) =
            (now.jobs - told.jobs, now.prepare_ns - told.prepare_ns, now.file_ns - told.file_ns);
        let held = self.screen.as_ref().map(|screen| {
            let view = screen.view();
            view.live().0.saturating_sub(view.first().0)
        });
        eprintln!(
            "kd-write-cycle t={:.3} session={} generation={} at={why} written={written} held_lines={} facts={} facts_ms={:.1} facts_us_per_call={:.1} bodies_per_call={:.1} worker_writes={} worker_prepare_ms={:.1} worker_file_ms={:.1} stretch_facts={facts} stretch_facts_us_per_call={:.1} stretch_bodies_per_call={:.1} stretch_worker_writes={jobs} stretch_worker_prepare_us_per_write={:.1} stretch_worker_file_us_per_write={:.1} {peak} {holds} {causes}",
            cut_trace::START.elapsed().as_secs_f64(),
            self.session.0,
            self.sender.generation,
            held.map_or("-".to_string(), |held| held.to_string()),
            now.facts,
            ms(now.facts_ns),
            per(now.facts_ns, now.facts),
            if now.facts == 0 { 0.0 } else { now.bodies as f64 / now.facts as f64 },
            now.jobs,
            ms(now.prepare_ns),
            ms(now.file_ns),
            per(facts_ns, facts),
            if facts == 0 { 0.0 } else { bodies as f64 / facts as f64 },
            per(prepare_ns, jobs),
            per(file_ns, jobs),
        );
    }

    /// What the history held as the facts begun at `at` were gathered, left
    /// for the bench's allocator: their own sums, and the lines held.
    #[cfg(feature = "bench-window")]
    fn tell_heap(&self, at: Instant, memory: policy::Memory, unwritten: Unwritten) {
        let Some(screen) = &self.screen else {
            return;
        };
        let view = screen.view();
        self.window.heap.tell(HeapFacts {
            session: self.session.0,
            at_ns: cut_trace::since_start(at),
            beyond_window: memory.beyond_window,
            in_flight: memory.in_flight,
            retained: memory.retained,
            protected: memory.protected,
            unwritten_blocks: unwritten.blocks,
            unwritten_lines: unwritten.lines,
            held_lines: view.live().0.saturating_sub(view.first().0),
        });
    }

    /// One line on the standard error for a cut the policy chose and VT
    /// applied — `trim`, `make-room` or `evict` through `through` — in a
    /// bench build only: by what `facts` held when it was decided, every
    /// reason that was true, the spill phase `phase` then, and the first
    /// held line before it, after it and after the last cut traced. Nothing is read of the history beyond
    /// what was gathered for the decision.
    #[cfg(feature = "bench-window")]
    fn trace_cut(
        &mut self,
        cut: &str,
        through: LineNo,
        outcome: Option<WindowOutcome>,
        facts: &Facts,
        first_before: Option<LineNo>,
        phase: Phase,
    ) {
        let applied = match outcome {
            Some(WindowOutcome::Applied) => "applied",
            Some(WindowOutcome::AppliedNeed(_)) => "applied-need",
            Some(WindowOutcome::Deferred | WindowOutcome::Stale) | None => return,
        };
        if !self.window.cycle.cut {
            self.window.cycle.cut = true;
            self.tell_cycle("first-cut");
            self.tell_passage("first-cut");
            self.tell_budget("first-cut");
        }
        let first_after = self.screen.as_ref().map(|screen| screen.view().first());
        let since = std::mem::replace(&mut self.window.traced, first_after);
        let memory = facts.memory();
        let mut reasons = Vec::new();
        if let Some(memory) = &memory {
            if memory.over_most() {
                reasons.push("over-most".to_string());
            }
            if memory.over_last() {
                reasons.push("over-last".to_string());
            }
            if memory.over_limit() {
                reasons.push("over-limit".to_string());
            }
        }
        if facts.overdue {
            reasons.push("overdue".to_string());
        }
        match &facts.room {
            Some(NoRoom::Leaving { kept }) => reasons.push(format!("room-leaving(kept={kept})")),
            Some(NoRoom::Missing { room, bytes, .. }) => {
                let room = match room {
                    Room::Quota => "quota",
                    Room::Disk => "disk",
                };
                reasons.push(format!("room-{room}-missing({bytes})"));
            }
            None => {}
        }
        let line = |line: Option<LineNo>| line.map_or("-".to_string(), |line| line.0.to_string());
        let tail = match facts.boundary {
            policy::Boundary::Ready(tail) => tail.first(),
            policy::Boundary::NotReady | policy::Boundary::FrameOpen => None,
        };
        let held = |memory: Option<&policy::Memory>, of: fn(&policy::Memory) -> u64| {
            memory.map_or("-".to_string(), |memory| of(memory).to_string())
        };
        let memory = memory.as_ref();
        eprintln!(
            "kd-window-cut t={:.3} session={} generation={} cut={cut} outcome={applied} reasons={} through={} tail_first={} first_before={} first_after={} first_after_last_cut={} write={:?} phase={:?} waiting={} in_flight={} retained={} protected={} beyond_window={}",
            cut_trace::START.elapsed().as_secs_f64(),
            self.session.0,
            self.sender.generation,
            if reasons.is_empty() { "-".to_string() } else { reasons.join(",") },
            through.0,
            line(tail),
            line(first_before),
            line(first_after),
            line(since),
            facts.write,
            phase,
            held(memory, policy::Memory::waiting),
            held(memory, |memory| memory.in_flight),
            held(memory, |memory| memory.retained),
            held(memory, |memory| memory.protected),
            held(memory, |memory| memory.beyond_window),
        );
    }

    /// A cleanup the person asked for: the oldest history the domain lets go
    /// ([`policy::clearing`]), decided and cut at one protected tail in this
    /// one step, and only while the size is settled and no frame is open, as
    /// no records gathered then tell all. A cut that cannot be made now is
    /// told as not made, and not decided again on newer output. The stuck
    /// records are tried once more whatever came of the cut, which cuts no
    /// line. `answer` hears it once the views are shown anew.
    pub(super) fn clear(&mut self, answer: ClearAnswer) -> Flow {
        let mut queue = VecDeque::new();
        let cleared = self.cut_cleared(&mut queue);
        if self.screen.is_some() {
            self.spill_resumed(spilling::Event::Cleaned);
        }
        let flow = self.run_steps(queue);
        answer.tell(cleared);
        flow
    }

    fn cut_cleared(&mut self, queue: &mut VecDeque<Step>) -> Cleared {
        if self.screen.is_none() {
            return Cleared::Closed;
        }
        if terminal::unsettled(&self.machine) || self.machine.holds() {
            return Cleared::NotApplied;
        }
        let Some(screen) = self.screen.as_mut() else {
            return Cleared::Closed;
        };
        if screen.has_pending_frame() {
            return Cleared::NotApplied;
        }
        let Ok(tail) = screen.protected_tail(WINDOW_ROWS) else {
            return Cleared::NotApplied;
        };
        let clearing = policy::clearing(tail, &screen.held_records());
        let Some(through) = clearing.through else {
            return Cleared::Nothing {
                kept: clearing.kept,
            };
        };
        match screen.apply_window(WindowAction::Clear { through }, WINDOW_ROWS, tail) {
            WindowOutcome::Applied => {}
            WindowOutcome::AppliedNeed(need) => self.request_geometry(need.reserve, queue),
            WindowOutcome::Deferred | WindowOutcome::Stale => return Cleared::NotApplied,
        }
        let over = self.drain_cleared();
        queue.extend(over.into_iter().map(Step::Copies));
        queue.push_back(Step::Terminal(terminal::Event::Limited));
        self.window_progress();
        #[cfg(feature = "bench-window")]
        self.gather_because(cut_trace::Cause::Other);
        Cleared::Applied {
            kept: clearing.kept,
        }
    }

    /// What the policy goes by while writing is stopped for a want of room,
    /// told in bytes, that dropping history may give; none otherwise. The
    /// bodies take `memory`, and `first` is the oldest protected line.
    fn no_room(&self, memory: Option<policy::Memory>, first: Option<LineNo>) -> Option<NoRoom> {
        let Phase::Paused { stop, .. } = self.spilling.phase() else {
            return None;
        };
        let (room, bytes) = match stop {
            Stop::Quota { missing, .. } => (Room::Quota, missing),
            Stop::NoSpace {
                missing: Some(missing),
            } => (Room::Disk, missing),
            Stop::NoSpace { missing: None } | Stop::Refused | Stop::Failed => return None,
        };
        if self.spilling.leaving() {
            return Some(NoRoom::Leaving {
                kept: self.spilling.kept(),
            });
        }
        if self.spilling.futile() {
            return None;
        }
        let ends = self.screen.as_ref()?.record_ends(bytes);
        Some(NoRoom::missing(room, bytes, memory, first, ends))
    }

    /// A write-budget wake resumes only the waiting window request, after a
    /// fresh decision or on the last one while it stands
    /// ([`Feeder::write_again`]): whether it does. A late wake without a
    /// waiting request is ignored.
    pub(super) fn window_write_wake(&mut self) -> bool {
        if !matches!(self.spilling.phase(), Phase::WaitingBudget { .. })
            || !self.packer.is_waiting(self.sender, Kind::Write)
        {
            return false;
        }
        self.window.wake = true;
        self.window.dirty = true;
        self.window.output_due = None;
        true
    }

    /// One turn of the window policy, the steps it owes carried out.
    pub(super) fn window_turn(&mut self) -> Flow {
        let mut queue = VecDeque::new();
        self.settle_window(&mut queue);
        self.run_steps(queue)
    }
}
