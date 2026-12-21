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
use crate::domain::window::{Decision, Facts, NoRoom, Room};
use crate::infrastructure::terminals::Cleared;

/// The cuts traced in a bench build ([`Feeder::trace_cut`]): their times
/// count from the first terminal the process opened.
#[cfg(feature = "bench-window")]
mod cut_trace {
    use std::sync::LazyLock;
    use std::time::Instant;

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
struct WriteChoice {
    target: u64,
    keep: usize,
    tail: ProtectedTail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WriteWait {
    target: u64,
    keep: usize,
    tail: ProtectedTail,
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
    current: Option<WriteChoice>,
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
            current: None,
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
        }
    }

    pub(super) fn continuation_started(&mut self) {
        self.scheduled = false;
    }

    pub(super) fn current_tail(&self) -> Option<ProtectedTail> {
        self.current.map(|choice| choice.tail)
    }

    pub(super) fn remember_wait(&mut self, target: u64, keep: usize, tail: Option<ProtectedTail>) {
        self.wait = tail.map(|tail| WriteWait { target, keep, tail });
    }

    pub(super) fn clear_write_wait(&mut self) {
        self.wait = None;
    }

    pub(super) fn no_job(&mut self, target: u64) {
        self.no_job.insert(target);
    }
}

impl Feeder {
    /// Marks a material fact change: clears targeted NoJob skips and
    /// coalesces one future evaluation behind already queued messages.
    pub(super) fn window_facts_changed(&mut self) {
        self.window.dirty = true;
        self.window.no_job.clear();
        self.window.output_due = None;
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
    /// deadline. A full collection already requested, geometry wait, deferred
    /// frame/width wait, or pending continuation will cover it instead.
    pub(super) fn window_delay_changed(&mut self) {
        if self.screen.is_none()
            || self.window.dirty
            || self.window.scheduled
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
        self.window.dirty = true;
        self.window.no_job.clear();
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
    /// behind queued input and Stop.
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
        }
        if self.window.width_deferred && !width_wait {
            self.window.width_deferred = false;
            self.window.dirty = true;
            self.window.output_due = None;
        }
        if self.window.output_due.is_some_and(|deadline| now >= deadline) {
            self.window_facts_changed();
        }
        if self.window.signal != Some(signal) {
            let previous = self.window.signal;
            self.window.signal = Some(signal);
            if geometry {
                // Geometry resolution gathers the latest facts and signals
                // the window itself.
            } else if previous.is_some_and(|earlier| signal.ordinary_change(earlier)) {
                if !self.window.dirty
                    && !self.window.scheduled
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
            return;
        }
        if self.window.dirty {
            self.schedule_window_continue();
        }
    }

    /// `event` told to the overload's machine, its timer armed, and what it
    /// asks carried out.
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
    /// machine's waiting choice before a non-write decision.
    fn window_wait_clear(&mut self) {
        let had_wait = self.window.wait.take().is_some();
        if had_wait && self.packer.is_waiting(self.sender, Kind::Write) {
            self.packer.withdraw(self.sender, Kind::Write);
        }
        let waiting = matches!(self.spilling.phase(), Phase::WaitingBudget { .. });
        if waiting {
            self.spill_window_choice(None, 0);
        }
        self.window.wake = false;
        if had_wait && !waiting {
            self.spill_window_choice(None, 0);
        }
    }

    /// Selects one exact body and starts or refreshes its write attempt. The
    /// waiting request is the body's: for the same body it keeps its place in
    /// the queue while its keep, tail and estimate are asked again where it
    /// waits; only another body withdraws it before the new request.
    fn start_window_write(&mut self, target: u64, keep: usize, tail: ProtectedTail) {
        if self.window.wait.is_some_and(|wait| wait.target != target) {
            self.packer.withdraw(self.sender, Kind::Write);
            self.window.clear_write_wait();
        }
        self.window.current = Some(WriteChoice { target, keep, tail });
        self.spill_window_choice(Some(target), keep);
        self.window.current = None;
        self.window.wake = false;
        match self.spilling.phase() {
            Phase::Active { .. } => self.window_progress(),
            Phase::Idle if !self.window.no_job.contains(&target) => self.window_progress(),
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
    pub(super) fn settle_window(&mut self, queue: &mut VecDeque<Step>) {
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
        for body in &mut raw.bodies {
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
        }
        facts.room = self.no_room();
        if let Some(memory) = facts.memory() {
            self.window.protected = tail.and_then(|tail| tail.first());
            self.step_overload(if memory.overloaded() {
                overload::Event::Over
            } else {
                overload::Event::Within
            });
        }
        facts.overdue = self.window.overload.overdue();
        #[cfg(feature = "bench-window")]
        let first_before = self.screen.as_ref().map(|screen| screen.view().first());
        // The spill phase as the cut is decided, before a cut clears the
        // write wait: a budget or readiness wait stays named.
        #[cfg(feature = "bench-window")]
        let phase_before = self.spilling.phase();
        let decision = policy::decide(&facts);
        match decision {
            Decision::Wait => self.window_wait_clear(),
            Decision::Release { body } => {
                if !waiting_budget {
                    self.window_wait_clear();
                }
                let outcome = match (tail, self.screen.as_mut()) {
                    (Some(tail), Some(screen)) => Some(screen.apply_window(
                        WindowAction::ReleaseBody { made: body.0 },
                        rows,
                        tail,
                    )),
                    _ => None,
                };
                if matches!(outcome, Some(WindowOutcome::Applied)) {
                    self.step_overload(overload::Event::Progress);
                    self.window_progress();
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
            Decision::Write { body } => {
                let Some(tail) = tail else {
                    self.window_wait_clear();
                    self.window.no_job(body.0);
                    return;
                };
                let keep = match self
                    .screen
                    .as_ref()
                    .and_then(|screen| screen.keep_for_protected_tail(tail, rows))
                {
                    Some(keep) => keep,
                    None => {
                        self.window_wait_clear();
                        self.window.no_job(body.0);
                        return;
                    }
                };
                // A request unchanged waits for its wake; one for the same
                // body with a new keep or tail is asked again where it waits.
                if waiting_budget
                    && !woke
                    && self.window.wait.is_some_and(|wait| {
                        wait.target == body.0 && wait.keep == keep && wait.tail == tail
                    })
                {
                    return;
                }
                if !waiting_budget {
                    self.window_wait_clear();
                }
                self.start_window_write(body.0, keep, tail);
            }
        }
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

    /// One `kd-write-cycle` line on the standard error: why it is told, the records finished, the window facts gathered
    /// — calls, time, bodies they held — and the worker's spill writes, each
    /// so far and since the last line; the history's held lines now. The
    /// worker's time is its own thread's, never added to the feeder's.
    #[cfg(feature = "bench-window")]
    fn tell_cycle(&mut self, why: &str) {
        use crate::infrastructure::packer::write_cost;
        use std::sync::atomic::Ordering::Relaxed;
        let cycle = &mut self.window.cycle;
        cycle.now.jobs = write_cost::JOBS.load(Relaxed);
        cycle.now.prepare_ns = write_cost::PREPARE_NS.load(Relaxed);
        cycle.now.file_ns = write_cost::FILE_NS.load(Relaxed);
        let (now, told) = (cycle.now, cycle.told);
        cycle.told = now;
        let written = cycle.written;
        let ms = |ns: u64| ns as f64 / 1e6;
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
            "kd-write-cycle t={:.3} session={} generation={} at={why} written={written} held_lines={} facts={} facts_ms={:.1} facts_us_per_call={:.1} bodies_per_call={:.1} worker_writes={} worker_prepare_ms={:.1} worker_file_ms={:.1} stretch_facts={facts} stretch_facts_us_per_call={:.1} stretch_bodies_per_call={:.1} stretch_worker_writes={jobs} stretch_worker_prepare_us_per_write={:.1} stretch_worker_file_us_per_write={:.1}",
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
        Cleared::Applied {
            kept: clearing.kept,
        }
    }

    /// What the policy goes by while writing is stopped for a want of room,
    /// told in bytes, that dropping history may give; none otherwise.
    fn no_room(&self) -> Option<NoRoom> {
        let Phase::Paused { stop, .. } = self.spilling.phase() else {
            return None;
        };
        let (room, bytes) = match stop {
            Stop::Quota { missing } => (Room::Quota, missing),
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
        let held = self.screen.as_ref()?.held_records();
        Some(NoRoom::Missing { room, bytes, held })
    }

    /// A write-budget wake resumes only the waiting window request after a
    /// fresh decision. A late wake without a waiting request is ignored.
    pub(super) fn window_write_wake(&mut self) {
        if !matches!(self.spilling.phase(), Phase::WaitingBudget { .. })
            || !self.packer.is_waiting(self.sender, Kind::Write)
        {
            return;
        }
        self.window.wake = true;
        self.window.dirty = true;
        self.window.output_due = None;
    }
}
