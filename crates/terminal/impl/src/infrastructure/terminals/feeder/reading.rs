//! The feeder's history-read path: one coalesced [`Reads`] attempt at a time,
//! joined to the VT read cell and the packer worker without duplicating the
//! [`Reads`] machine's selection or priority rules. The VT cell and budget
//! reservation are obtained together before the attempt is issued, and a
//! started read is always finished once by its worker or its owner.

use std::collections::VecDeque;

use keepdeck_fsm::Next;
use keepdeck_vt::{
    Need, ReadAvailability, ReadFinish as VtReadFinish, ReadJob, ReadKind as VtReadKind,
    ReadOutcome as VtReadOutcome, RenderView,
};

use super::{Feeder, Flow, Inbound, Step};
use crate::domain::layout::ViewId;
use crate::domain::packing::Kind;
use crate::domain::reads::{
    self, AttemptId, Choice, Effect, Event, Outcome, Priority, ReadKind, RequestId, Source,
};
use crate::domain::views;
use crate::infrastructure::packer::{
    ReadRequest, SpillReadData, SpillReadFailure, SpillReadResult,
};

/// What one attempt to join a chosen read need to VT produced.
enum IssueStep {
    /// A request is now queued or running on the worker.
    Active,
    /// The budget put the request in its wait queue; a Wake retries it.
    Waiting,
    /// VT temporarily could not issue a cell; Keep the needs for Ready, Wake
    /// or a frame close to retry.
    Temporary,
    /// VT reported the record missing or invalid; fail its needs without
    /// waiting.
    Unavailable,
    /// The issued attempt ended synchronously and notified its consumers.
    Finished,
}

impl Feeder {
    /// Register synchronously, but only admit work after the current draw
    /// and any other consumers of the installed record have returned.
    pub(super) fn request_frame_read(
        &mut self,
        view: ViewId,
        attempt: views::Attempt,
        need: Need,
        queue: &mut VecDeque<Step>,
    ) -> Option<RequestId> {
        if let Some((target, request, current)) = self.views.frame_wait(view) {
            if target == attempt && current == need {
                return Some(request);
            }
        }
        let id = self.next_frame_request?;
        let request = RequestId(id);
        self.step_views(
            views::Event::Waiting {
                view,
                attempt,
                request,
                need,
            },
            queue,
        );
        if self.views.frame_wait(view) != Some((attempt, request, need)) {
            return None;
        }
        self.next_frame_request = id.checked_add(1);
        self.apply_read_event(Event::Need {
            source: Source::Frame(view),
            request,
            reserve: need.reserve,
            kind: match need.kind {
                VtReadKind::Geometry => ReadKind::Geometry,
                VtReadKind::Full => ReadKind::Full,
            },
            priority: Priority::Visible,
        });
        queue.push_back(Step::Reads);
        Some(request)
    }

    /// Synchronous handoff for the pending seek or row walk. The borrow
    /// ends here, before the next admission. Frame assembly is not wired yet.
    pub(super) fn resume_frame(_view: RenderView<'_>, _resume: views::Resume) {}

    /// Applies one consumer need/cancellation and tries to issue the current
    /// read choice if no attempt is already running.
    pub(super) fn read_event(&mut self, event: Event) -> Flow {
        match event {
            Event::Need { .. } | Event::Cancel { .. } => {
                self.apply_read_event(event);
                self.drive_reads();
            }
            _ => {}
        }
        Flow::On
    }

    /// Feeds one Started notification from the worker into [`Reads`].
    pub(super) fn read_started(&mut self, attempt: AttemptId) -> Flow {
        self.apply_read_event(Event::Started { attempt });
        Flow::On
    }

    /// Applies one worker read result, frees or installs its VT cell as
    /// required, and then tries the next waiting read.
    pub(super) fn read_finished(&mut self, result: SpillReadResult) -> Flow {
        if self.finish_read_result(result) {
            self.window_delay_changed();
            self.drive_reads();
        }
        Flow::On
    }

    /// Stop at one live attempt or a temporary wait. A synchronous failure
    /// removes its consumers before the next choice, so another record
    /// does not have to wait for a wake that will never arrive.
    pub(super) fn drive_reads(&mut self) {
        loop {
            if self.reads.attempt().is_some() {
                return;
            }
            let Some(choice) = self.reads.choice() else {
                self.withdraw_read_wait();
                return;
            };
            match self.try_issue_read(choice) {
                IssueStep::Active | IssueStep::Waiting | IssueStep::Temporary => return,
                IssueStep::Finished => continue,
                IssueStep::Unavailable => {
                    self.apply_read_event(Event::Unavailable {
                        reserve: choice.reserve,
                    });
                }
            }
        }
    }

    pub(super) fn apply_read_event(&mut self, event: Event) {
        let Next { state, effects } = reads::update(&self.reads, event);
        if let Some(state) = state {
            self.reads = state;
        }
        // All recipients precede any Step::Reads appended by a consumer.
        let mut deliveries = VecDeque::new();
        for effect in effects {
            self.carry_out_read(effect, &mut deliveries);
        }
        if !deliveries.is_empty() {
            self.run_steps(deliveries);
        }
    }

    fn carry_out_read(&mut self, effect: Effect, deliveries: &mut VecDeque<Step>) {
        match effect {
            // Enqueue is carried out directly by try_issue_read, where the
            // VT job and reservation just obtained are held together.
            Effect::Enqueue { .. } => {}
            Effect::Promote { attempt, .. } => {
                self.packer.promote_read(self.sender, attempt);
            }
            Effect::Cancel { attempt } => {
                if let Some(request) = self.packer.cancel_read(self.sender, attempt) {
                    self.release_unrun_read(request);
                    self.apply_read_event(Event::Finished {
                        attempt,
                        outcome: Outcome::Cancelled,
                    });
                }
                // A started job cannot be cancelled by the queue; its worker
                // result will finish this attempt exactly once.
            }
            Effect::Loaded { source, request } | Effect::Failed { source, request } => match source {
                Source::Window => self.window_read_done(request),
                Source::Frame(view) => {
                    let Some((attempt, current, _)) = self.views.frame_wait(view) else {
                        return;
                    };
                    if current != request {
                        return;
                    }
                    let event = match effect {
                        Effect::Loaded { .. } => views::Event::Loaded { view, attempt, request },
                        _ => views::Event::Failed { view, attempt, request },
                    };
                    deliveries.push_back(Step::Views(event));
                }
            },
        }
    }

    fn withdraw_read_wait(&mut self) {
        if self.read_waiting {
            self.packer.withdraw(self.sender, Kind::Read);
            self.read_waiting = false;
        }
    }

    fn release_unrun_read(&mut self, request: ReadRequest) {
        let cancelled = match &mut self.screen {
            Some(screen) => screen.cancel_read(request.job),
            None => false,
        };
        drop(request);
        if cancelled {
            self.window_delay_changed();
        }
    }

    fn cancel_obtained_read(&mut self, job: ReadJob) {
        let cancelled = match &mut self.screen {
            Some(screen) => screen.cancel_read(job),
            None => false,
        };
        if cancelled {
            self.window_delay_changed();
        }
    }

    fn try_issue_read(&mut self, choice: Choice) -> IssueStep {
        if self.screen.is_none() {
            self.withdraw_read_wait();
            return IssueStep::Unavailable;
        }
        let vt_kind = match choice.kind {
            ReadKind::Geometry => VtReadKind::Geometry,
            ReadKind::Full => VtReadKind::Full,
        };
        let outcome = {
            let screen = self.screen.as_mut().expect("screen checked above");
            let packer = &*self.packer;
            let sender = self.sender;
            screen.take_read_job_with(choice.reserve, vt_kind, |estimate| {
                packer.reserve(sender, Kind::Read, estimate, choice.priority)
            })
        };
        match outcome {
            VtReadOutcome::Waiting => {
                self.read_waiting = true;
                IssueStep::Waiting
            }
            VtReadOutcome::NoJob => {
                self.withdraw_read_wait();
                let availability = match &self.screen {
                    Some(screen) => screen.read_availability(choice.reserve, vt_kind),
                    None => ReadAvailability::Missing,
                };
                match availability {
                    ReadAvailability::FramePending | ReadAvailability::Busy => {
                        IssueStep::Temporary
                    }
                    ReadAvailability::Missing
                    | ReadAvailability::Invalid
                    | ReadAvailability::Ready => IssueStep::Unavailable,
                }
            }
            VtReadOutcome::Issued { job, token } => {
                self.read_waiting = false;
                self.issue_obtained_read(choice, job, token)
            }
        }
    }

    fn issue_obtained_read(
        &mut self,
        choice: Choice,
        job: ReadJob,
        token: crate::infrastructure::packer::Reserved,
    ) -> IssueStep {
        let Next { state, effects } = reads::update(&self.reads, Event::Issue);
        if let Some(state) = state {
            self.reads = state;
        }
        let mut enqueue = None;
        for effect in effects {
            if let Effect::Enqueue {
                attempt,
                reserve,
                kind,
                priority,
            } = effect
            {
                enqueue = Some((attempt, reserve, kind, priority));
            }
        }
        let Some((attempt, reserve, kind, priority)) = enqueue else {
            self.cancel_obtained_read(job);
            drop(token);
            return IssueStep::Unavailable;
        };
        if reserve != choice.reserve || kind != choice.kind {
            self.cancel_obtained_read(job);
            drop(token);
            self.apply_read_event(Event::Finished {
                attempt,
                outcome: Outcome::Cancelled,
            });
            return IssueStep::Finished;
        }
        let request = ReadRequest {
            attempt,
            kind,
            priority,
            job,
            reservation: token,
        };
        let started_inbox = self.inbox.clone();
        let finished_inbox = self.inbox.clone();
        let sent = self.packer.read_spill(
            request,
            move || {
                let _ = started_inbox.send(Inbound::ReadStarted(attempt));
            },
            move |result| {
                let _ = finished_inbox.send(Inbound::ReadFinished(result));
            },
        );
        match sent {
            Ok(()) => IssueStep::Active,
            Err(request) => {
                let attempt = request.attempt;
                self.release_unrun_read(request);
                self.apply_read_event(Event::Finished {
                    attempt,
                    outcome: Outcome::Cancelled,
                });
                IssueStep::Finished
            }
        }
    }

    /// Applies the VT finish status shared by full and geometry-only reads.
    /// Returns `None` after `Pending` released the attempt for a later frame
    /// close retry; an installed result is `Loaded` and a stale one fails
    /// after freeing its own VT cell.
    fn finish_installed(
        &mut self,
        attempt: AttemptId,
        job: ReadJob,
        status: VtReadFinish,
    ) -> Option<Outcome> {
        match status {
            VtReadFinish::Installed => Some(Outcome::Loaded),
            VtReadFinish::Pending => {
                // VT freed the read cell once; release the attempt here and
                // let the caller drop its reservation, keeping current needs
                // for the next frame-close Step::Reads.
                self.apply_read_event(Event::Release { attempt });
                self.window_delay_changed();
                None
            }
            VtReadFinish::Stale => {
                self.cancel_obtained_read(job);
                Some(Outcome::Failed)
            }
        }
    }

    fn finish_read_result(&mut self, result: SpillReadResult) -> bool {
        let SpillReadResult {
            request,
            data,
            removal,
        } = result;
        // Every read result carries an independent removal outcome; account
        // it once before any early return or frame decision.
        self.account_read_removal(request.job.reserve(), removal);
        let attempt = request.attempt;
        let kind = request.kind;
        let job = request.job;
        let own = self.reads.attempt().is_some_and(|active| {
            active.id == attempt && active.reserve == job.reserve() && active.kind == kind
        });
        if !own {
            // A stale result is never installed over a newer attempt; its
            // copy of the job can only free its own still-matching VT cell.
            // It must not drive or change a newer attempt either.
            self.cancel_obtained_read(job);
            drop(request);
            return false;
        }
        let outcome = match (data, kind) {
            (Ok(SpillReadData::Full(done)), ReadKind::Full) => {
                let status = match &mut self.screen {
                    Some(screen) => screen.finish_read_status(done),
                    None => VtReadFinish::Stale,
                };
                self.finish_installed(attempt, job, status)
            }
            (Ok(SpillReadData::Geometry(done)), ReadKind::Geometry) => {
                let status = match &mut self.screen {
                    Some(screen) => screen.finish_geometry_status(done),
                    None => VtReadFinish::Stale,
                };
                self.finish_installed(attempt, job, status)
            }
            (Ok(SpillReadData::Full(_)), _) | (Ok(SpillReadData::Geometry(_)), _) => {
                self.cancel_obtained_read(job);
                Some(Outcome::Failed)
            }
            (Err(SpillReadFailure::Error(_)), _) | (Err(SpillReadFailure::Panicked), _) => {
                self.cancel_obtained_read(job);
                Some(Outcome::Failed)
            }
        };
        let Some(outcome) = outcome else {
            drop(request);
            return false;
        };
        self.apply_read_event(Event::Finished { attempt, outcome });
        drop(request);
        true
    }
}
