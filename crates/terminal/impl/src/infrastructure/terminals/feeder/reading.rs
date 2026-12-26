//! The feeder's history-read path: one coalesced [`Reads`] attempt at a time,
//! joined to the VT read cell and the packer worker without duplicating the
//! [`Reads`] machine's selection or priority rules. The VT cell and budget
//! reservation are obtained together before the attempt is issued, and a
//! started read is always finished once by its worker or its owner.

use std::collections::VecDeque;
use std::io;

use keepdeck_fsm::Next;
use keepdeck_vt::{
    Need, ReadAvailability, ReadFinish as VtReadFinish, ReadJob, ReadKind as VtReadKind,
    ReadOutcome as VtReadOutcome, Reserve, Toward,
};

use super::{seating, Feeder, Flow, Inbound, Step};
use crate::domain::jumps::{self, PassId};
use crate::domain::layout::ViewId;
use crate::domain::packing::Kind;
use crate::domain::reads::{
    self, AttemptId, Choice, Effect, Event, Outcome, Priority, ReadKind, RequestId, Source,
};
use crate::domain::views;
use crate::domain::views::tinting::Laid;
use crate::infrastructure::packer::{
    ReadRequest, SpillReadData, SpillReadFailure, SpillReadResult,
};
use crate::infrastructure::spill_file::Error;

/// What one attempt to join a chosen read need to VT produced.
enum IssueStep {
    /// A request is now queued or running on the worker.
    Active,
    /// The budget put the request in its wait queue; a Wake retries it.
    Waiting,
    /// VT temporarily could not issue a cell; Keep the needs for Ready, Wake
    /// or a frame close to retry.
    Temporary,
    /// VT holds the record and cannot have it read; fail its needs without
    /// waiting.
    Unavailable,
    /// VT holds the record no more, or the screen is down; end its needs
    /// without waiting.
    Vanished,
    /// The issued attempt ended before the worker took it.
    Cancelled(AttemptId),
}

/// The record `need` names, asked for by `source`.
pub(super) fn needed(
    source: Source,
    request: RequestId,
    need: Need,
    priority: Priority,
) -> Event {
    Event::Need {
        source,
        request,
        reserve: need.reserve,
        kind: match need.kind {
            VtReadKind::Geometry => ReadKind::Geometry,
            VtReadKind::Full => ReadKind::Full,
        },
        priority,
    }
}

impl Feeder {
    /// Register synchronously, but only admit work after the current draw
    /// and any other consumers of the installed record have returned.
    pub(super) fn request_frame_read(
        &mut self,
        view: ViewId,
        attempt: views::Attempt,
        need: Need,
        progress: Option<Box<views::seating::Progress>>,
        laid: Option<Laid>,
        queue: &mut VecDeque<Step>,
    ) {
        let Some(id) = self.next_frame_request else {
            return;
        };
        let screen = self.screen.as_ref();
        self.views.reads_past(view, attempt, need.reserve, |dropped| {
            screen.is_some_and(|screen| {
                screen.read_availability(dropped, VtReadKind::Geometry) == ReadAvailability::Missing
            })
        });
        self.step_views(
            views::Event::Waiting {
                view,
                attempt,
                request: RequestId(id),
                need,
                progress,
                laid,
            },
            queue,
        );
    }

    pub(super) fn submit_frame_read(
        &mut self,
        view: ViewId,
        request: RequestId,
        need: Need,
        queue: &mut VecDeque<Step>,
    ) {
        self.next_frame_request = request.0.checked_add(1);
        self.queue_read(
            needed(Source::Frame(view), request, need, Priority::Visible),
            queue,
        );
    }

    /// Tell the views what is missing past the frame just shown in `view`,
    /// after whatever else is to be done. What the frame shows counts as
    /// used first, so that a record read ahead takes another's place.
    pub(super) fn look_ahead(
        &mut self,
        view: ViewId,
        attempt: views::Attempt,
        toward: Toward,
        queue: &mut VecDeque<Step>,
    ) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        self.views.observe(seating::facts(screen));
        screen.touch_shown(view.0);
        let found = self.views.look_ahead(&screen.view(), view, attempt, toward);
        queue.extend(found.map(Step::Views));
    }

    /// Ask for `record` whole, which `view` comes to next.
    pub(super) fn read_ahead(
        &mut self,
        view: ViewId,
        request: RequestId,
        record: Reserve,
        queue: &mut VecDeque<Step>,
    ) {
        self.queue_read(
            Event::Need {
                source: Source::Ahead(view),
                request,
                reserve: record,
                kind: ReadKind::Full,
                priority: Priority::Background,
            },
            queue,
        );
    }

    /// Update the binding now. Admission waits for the current queue to drain.
    pub(super) fn queue_read(&mut self, event: Event, queue: &mut VecDeque<Step>) {
        self.apply_read_event(event, queue);
        queue.push_back(Step::Reads);
    }

    /// Feeds one Started notification from the worker into [`Reads`].
    pub(super) fn read_started(&mut self, attempt: AttemptId) -> Flow {
        let mut queue = VecDeque::new();
        self.apply_read_event(Event::Started { attempt }, &mut queue);
        self.run_steps(queue)
    }

    /// Applies one worker read result, frees or installs its VT cell as
    /// required, and then tries the next waiting read.
    pub(super) fn read_finished(&mut self, result: SpillReadResult) -> Flow {
        let mut queue = VecDeque::new();
        self.finish_read_result(result, &mut queue);
        self.run_steps(queue)
    }

    /// Try one choice. A synchronous failure queues its deliveries before
    /// the next choice, without waiting for another wake or nesting steps.
    pub(super) fn drive_reads(&mut self, queue: &mut VecDeque<Step>) {
        if self.reads.attempt().is_some() {
            return;
        }
        let Some(choice) = self.reads.choice() else {
            self.withdraw_read_wait();
            return;
        };
        let event = match self.try_issue_read(choice) {
            IssueStep::Active | IssueStep::Waiting | IssueStep::Temporary => return,
            IssueStep::Cancelled(attempt) => Event::Finished {
                attempt,
                outcome: Outcome::Cancelled,
            },
            IssueStep::Unavailable => Event::Unavailable {
                reserve: choice.reserve,
            },
            IssueStep::Vanished => Event::Vanished {
                reserve: choice.reserve,
            },
        };
        self.queue_read(event, queue);
    }

    fn apply_read_event(&mut self, event: Event, queue: &mut VecDeque<Step>) {
        let Next { state, effects } = reads::update(&self.reads, event);
        if let Some(state) = state {
            self.reads = state;
        }
        for effect in effects {
            self.carry_out_read(effect, queue);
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
                    self.apply_read_event(
                        Event::Finished {
                            attempt,
                            outcome: Outcome::Cancelled,
                        },
                        deliveries,
                    );
                }
                // A started job cannot be cancelled by the queue; its worker
                // result will finish this attempt exactly once.
            }
            Effect::Loaded { source, request }
            | Effect::Failed { source, request }
            | Effect::Dropped { source, request } => match source {
                Source::Window => self.window_read_done(request),
                Source::Frame(view) => {
                    let Some(attempt) = self.views.frame_attempt(view, request) else {
                        return;
                    };
                    let event = match effect {
                        Effect::Loaded { .. } => views::Event::Loaded { view, attempt, request },
                        Effect::Dropped { .. } => views::Event::Dropped { view, attempt, request },
                        _ => views::Event::Failed { view, attempt, request },
                    };
                    deliveries.push_back(Step::Views(event));
                }
                Source::Jump(pass) => {
                    let event = match effect {
                        Effect::Loaded { .. } => jumps::Event::Loaded { pass, request },
                        Effect::Dropped { .. } if self.left_awaited(pass, request) => {
                            jumps::Event::Gone { pass, request }
                        }
                        Effect::Dropped { .. } => jumps::Event::Dropped { pass, request },
                        _ => jumps::Event::Failed { pass, request },
                    };
                    deliveries.push_back(Step::Jumps(event));
                }
                Source::Text(view) => {
                    let event = match effect {
                        Effect::Loaded { .. } => views::Event::TextLoaded { view, request },
                        _ => views::Event::TextFailed { view, request },
                    };
                    deliveries.push_back(Step::Views(event));
                }
                // Loaded or not, no frame waits for it: one that did has its
                // own need for the record, and is answered by that.
                Source::Ahead(view) => {
                    let event = views::Event::AheadAnswered { view, request };
                    deliveries.push_back(Step::Views(event));
                }
                Source::Page(view) => {
                    let event = match effect {
                        Effect::Loaded { .. } => views::Event::PageLoaded { view, request },
                        _ => views::Event::PageFailed { view, request },
                    };
                    deliveries.push_back(Step::Views(event));
                }
                Source::Count(view) => {
                    let event = match effect {
                        Effect::Loaded { .. } => views::Event::CountLoaded { view, request },
                        _ => views::Event::CountFailed { view, request },
                    };
                    deliveries.push_back(Step::Views(event));
                }
            },
        }
    }

    /// Whether the record `pass` waits for by `request` left the history.
    fn left_awaited(&self, pass: PassId, request: RequestId) -> bool {
        let (Some(screen), Some(record)) = (&self.screen, self.jumps.awaited(pass, request)) else {
            return false;
        };
        screen.read_availability(record, VtReadKind::Geometry) == ReadAvailability::Missing
    }

    pub(super) fn withdraw_read_wait(&mut self) {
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
            return IssueStep::Vanished;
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
                    ReadAvailability::Missing => IssueStep::Vanished,
                    ReadAvailability::Invalid | ReadAvailability::Ready => IssueStep::Unavailable,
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
            return IssueStep::Cancelled(attempt);
        }
        let request = ReadRequest {
            attempt,
            kind,
            job,
            _reservation: token,
        };
        let started_inbox = self.inbox.clone();
        let finished_inbox = self.inbox.clone();
        let sent = self.packer.read_spill(
            request,
            priority,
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
                IssueStep::Cancelled(attempt)
            }
        }
    }

    /// Applies the VT finish status shared by full and geometry-only reads.
    /// A pending frame leaves the needs for the next frame close.
    fn finish_installed(&mut self, job: ReadJob, status: VtReadFinish) -> Option<Outcome> {
        match status {
            VtReadFinish::Installed => Some(Outcome::Loaded),
            VtReadFinish::Pending => None,
            VtReadFinish::Stale => {
                self.cancel_obtained_read(job);
                Some(Outcome::Cancelled)
            }
        }
    }

    /// What a read of `job` that came to `failure` ends as: a failure only
    /// while the session is open and the history holds the record.
    fn read_failed(&self, job: ReadJob, failure: &SpillReadFailure) -> Outcome {
        let closed = matches!(
            failure,
            SpillReadFailure::Error(Error::Io(error))
                if error.kind() == io::ErrorKind::NotConnected
        );
        let held = self.screen.as_ref().is_some_and(|screen| {
            screen.read_availability(job.reserve(), VtReadKind::Geometry)
                != ReadAvailability::Missing
        });
        if held && !closed {
            Outcome::Failed
        } else {
            Outcome::Cancelled
        }
    }

    fn finish_read_result(&mut self, result: SpillReadResult, queue: &mut VecDeque<Step>) {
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
            return;
        }
        let outcome = match (data, kind) {
            (Ok(SpillReadData::Full(done)), ReadKind::Full) => {
                let status = match &mut self.screen {
                    Some(screen) => screen.finish_read_status(done),
                    None => VtReadFinish::Stale,
                };
                self.finish_installed(job, status)
            }
            (Ok(SpillReadData::Geometry(done)), ReadKind::Geometry) => {
                let status = match &mut self.screen {
                    Some(screen) => screen.finish_geometry_status(done),
                    None => VtReadFinish::Stale,
                };
                self.finish_installed(job, status)
            }
            (Ok(SpillReadData::Full(_)), _) | (Ok(SpillReadData::Geometry(_)), _) => {
                self.cancel_obtained_read(job);
                Some(Outcome::Failed)
            }
            (Err(failure), _) => {
                self.cancel_obtained_read(job);
                Some(self.read_failed(job, &failure))
            }
        };
        match outcome {
            Some(outcome) => self.queue_read(Event::Finished { attempt, outcome }, queue),
            None => self.apply_read_event(Event::Release { attempt }, queue),
        }
        drop(request);
        self.window_delay_changed();
    }
}
