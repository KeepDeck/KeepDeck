//! The Pane's memory-window integration.
//!
//! The policy itself lives in [`crate::domain::window`]; this module gathers
//! its exact facts at the agreed store width, carries out one owner decision
//! per fact-changing event, and keeps budget and geometry waits without
//! rebuilding facts on unrelated frames or packets. Automatic activation is
//! off in the running application until stage 03; isolated integration tests
//! may enable it through [`Feeder::enable_window_policy`].

use std::collections::BTreeSet;

use keepdeck_vt::{
    ProtectedTail, ReadAvailability, ReadKind as VtReadKind, Reserve, WindowAction, WindowBoundary,
    WindowOutcome, WindowWriteState,
};

use super::Feeder;
use crate::domain::packing::Kind;
use crate::domain::reads;
use crate::domain::spilling::Phase;
use crate::domain::terminal;
use crate::domain::window as policy;
use crate::domain::window::{Decision, Facts};

/// Displayed history rows protected from memory pressure by the Pane window.
pub(super) const WINDOW_ROWS: usize = 5_000;

/// The read-needs source reserved for the window's geometry recovery.
pub(super) const GEOMETRY_SOURCE: reads::Source = reads::Source(u64::MAX);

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
    estimate: u64,
}

/// Per-Pane window-policy state that does not belong to either pure machine:
/// coalesced evaluation, pending budget request, geometry wait and bodies
/// skipped after a targeted `NoJob` until facts change.
pub(super) struct WindowDriver {
    enabled: bool,
    dirty: bool,
    wake: bool,
    geometry: Option<GeometryWait>,
    wait: Option<WriteWait>,
    current: Option<WriteChoice>,
    no_job: BTreeSet<u64>,
    next_request: Option<u64>,
}

impl WindowDriver {
    pub(super) fn new() -> Self {
        Self {
            enabled: false,
            dirty: false,
            wake: false,
            geometry: None,
            wait: None,
            current: None,
            no_job: BTreeSet::new(),
            next_request: Some(0),
        }
    }

    fn enable(&mut self) {
        self.enabled = true;
        self.dirty = true;
    }

    pub(super) fn current_tail(&self) -> Option<ProtectedTail> {
        self.current.map(|choice| choice.tail)
    }

    pub(super) fn wait_estimate_for(
        &self,
        target: u64,
        keep: usize,
        tail: Option<ProtectedTail>,
    ) -> Option<u64> {
        let wait = self.wait?;
        let same = wait.target == target
            && wait.keep == keep
            && tail.is_some_and(|tail| wait.tail == tail);
        same.then_some(wait.estimate)
    }

    pub(super) fn remember_wait(
        &mut self,
        target: u64,
        keep: usize,
        tail: Option<ProtectedTail>,
        estimate: u64,
    ) {
        self.wait = tail.map(|tail| WriteWait {
            target,
            keep,
            tail,
            estimate,
        });
    }

    pub(super) fn clear_write_wait(&mut self) {
        self.wait = None;
    }

    pub(super) fn no_job(&mut self, target: u64) {
        self.no_job.insert(target);
    }
}

impl Feeder {
    /// Enables the Pane window policy for isolated integration. Production
    /// construction leaves it off until the later terminal wiring stage.
    pub(super) fn enable_window_policy(&mut self) {
        self.window.enable();
    }

    /// Whether the Pane window policy is enabled for this feeder.
    pub(super) fn window_policy_enabled(&self) -> bool {
        self.window.enabled
    }

    /// Marks window facts changed and coalesces the next evaluation.
    pub(super) fn window_facts_changed(&mut self) {
        if !self.window.enabled {
            return;
        }
        self.window.dirty = true;
        self.window.no_job.clear();
    }

    /// Clears a geometry wait when its exact read request resolves. A stale
    /// request notification changes nothing.
    pub(super) fn window_read_done(
        &mut self,
        source: reads::Source,
        request: reads::RequestId,
    ) {
        if source != GEOMETRY_SOURCE {
            return;
        }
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

    /// Selects one exact body and starts or refreshes its write attempt. An
    /// unchanged waiting request is kept until admission; a changed target,
    /// boundary or estimate withdraws it before the new request.
    fn start_window_write(&mut self, target: u64, keep: usize, tail: ProtectedTail) {
        let same = self.window.wait.is_some_and(|wait| {
            wait.target == target && wait.keep == keep && wait.tail == tail
        });
        if self.window.wait.is_some() && !same {
            self.packer.withdraw(self.sender, Kind::Write);
            self.window.clear_write_wait();
        }
        self.window.current = Some(WriteChoice { target, keep, tail });
        self.spill_window_choice(Some(target), keep);
        self.window.current = None;
        self.window.wake = false;
        if matches!(self.spilling.phase(), Phase::Idle) {
            self.window.dirty = true;
        }
    }

    /// Requests geometry for the remaining trimmed head through the shared
    /// read-needs machine and VT read availability. A missing record cancels
    /// the wait without retrying.
    fn request_geometry(&mut self, reserve: Reserve) {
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
        self.apply_read_event(reads::Event::Need {
            source: GEOMETRY_SOURCE,
            request,
            reserve,
            kind: reads::ReadKind::Geometry,
            priority: reads::Priority::Background,
        });
        self.drive_reads();
    }

    /// One coalesced window-policy evaluation after the handling of an
    /// event. Facts are gathered only when enabled, dirty, not waiting on
    /// geometry, established width or a closed frame.
    pub(super) fn settle_window(&mut self) {
        if !self.window.enabled || !self.window.dirty {
            return;
        }
        self.window.dirty = false;
        if self.window.geometry.is_some() || self.screen.is_none() {
            return;
        }
        if terminal::unsettled(&self.machine) || self.machine.holds() {
            self.window.dirty = true;
            return;
        }
        let waiting_budget = matches!(self.spilling.phase(), Phase::WaitingBudget { .. });
        if waiting_budget && !self.window.wake {
            return;
        }
        if self
            .screen
            .as_ref()
            .is_some_and(|screen| screen.has_pending_frame())
        {
            self.window.dirty = true;
            return;
        }
        self.window.wake = false;

        let rows = WINDOW_ROWS;
        let mut raw = match &self.screen {
            Some(screen) => screen.window_facts(rows),
            None => return,
        };
        for body in &mut raw.bodies {
            if self.window.no_job.contains(&body.id) {
                body.executable = false;
            }
        }
        let write_unavailable = !self.packer.history_ready()
            || matches!(
                self.spilling.phase(),
                Phase::WaitingReady { .. } | Phase::Paused { .. } | Phase::Closed
            );
        if write_unavailable && raw.write == WindowWriteState::Ready {
            raw.write = WindowWriteState::Unavailable;
        }
        let tail = match raw.boundary {
            WindowBoundary::Ready(tail) => Some(tail),
            WindowBoundary::NotReady | WindowBoundary::FrameOpen => None,
        };
        let facts = Facts::from_vt(raw);
        let decision = policy::decide(&facts);
        match decision {
            Decision::Wait => self.window_wait_clear(),
            Decision::Release { body } => {
                self.window_wait_clear();
                let outcome = match (tail, self.screen.as_mut()) {
                    (Some(tail), Some(screen)) => Some(screen.apply_window(
                        WindowAction::ReleaseBody { made: body.0 },
                        rows,
                        tail,
                    )),
                    _ => None,
                };
                if matches!(outcome, Some(WindowOutcome::Applied)) {
                    self.window_facts_changed();
                }
            }
            Decision::Trim { through, .. } => {
                self.window_wait_clear();
                let outcome = match (tail, self.screen.as_mut()) {
                    (Some(tail), Some(screen)) => {
                        Some(screen.apply_window(WindowAction::Trim { through }, rows, tail))
                    }
                    _ => None,
                };
                match outcome {
                    Some(WindowOutcome::Applied) => self.window_facts_changed(),
                    Some(WindowOutcome::AppliedNeed(need)) => {
                        self.request_geometry(need.reserve);
                        self.window_facts_changed();
                    }
                    _ => {}
                }
            }
            Decision::Write { body } => {
                let Some(tail) = tail else {
                    self.window_wait_clear();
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
                        return;
                    }
                };
                self.start_window_write(body.0, keep, tail);
            }
        }
    }

    /// A write-budget wake resumes only the waiting window request after a
    /// fresh decision. A late wake without a waiting request is ignored.
    pub(super) fn window_write_wake(&mut self) -> bool {
        if !self.window.enabled
            || !self.spilling.is_window()
            || !matches!(self.spilling.phase(), Phase::WaitingBudget { .. })
            || !self.packer.is_waiting(self.sender, Kind::Write)
        {
            return false;
        }
        self.window.wake = true;
        self.window.dirty = true;
        true
    }
}
