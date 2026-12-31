use super::contact::{push_failure, Slot, Transfer};
use super::{conflict, guarded, journal::Journal, GitOperations, Handler, Response, Write};
use crate::domain::wire::{
    GitConflictAction, GitConflictActionRequest, GitConflictChoice, GitConflictOutcome as Outcome,
    GitFailure as Failure, GitTarget,
};
use crate::domain::{wire::GitStartRequest, Approval, Event, Observed, OperationWrite};
use keepdeck_fsm_runtime::{supervised, Events};
use keepdeck_git::operation::remote::connection::push;
use keepdeck_git::{
    checkout::Checkout,
    conflict::{self as file, Choice},
    operation::{branch, control},
};

impl GitOperations {
    pub async fn acknowledge_push(
        &self,
        owner: String,
        key: String,
        id: String,
    ) -> Result<(), Failure> {
        match self
            .operation(|ask| Event::AcknowledgePush {
                ask,
                owner,
                key,
                id,
                roots: (self.latest)(),
            })
            .await?
        {
            Outcome::Completed => Ok(()),
            _ => Err(Failure::Unavailable),
        }
    }

    pub async fn apply_conflict(
        &self,
        owner: String,
        key: String,
        request: GitConflictActionRequest,
    ) -> Result<Outcome, Failure> {
        self.operation(|ask| Event::ApplyConflict {
            ask,
            owner,
            key,
            request,
            roots: (self.latest)(),
        })
        .await
    }

    pub async fn start_plan(
        &self,
        owner: String,
        key: String,
        request: GitStartRequest,
    ) -> Result<Outcome, Failure> {
        self.operation(|ask| Event::StartPlan {
            ask,
            owner,
            key,
            request,
            roots: (self.latest)(),
        })
        .await
    }

    async fn operation(&self, event: impl FnOnce(u64) -> Event) -> Result<Outcome, Failure> {
        match self.requests.request(event).await {
            Response::Replied(Ok(Observed::OperationResult(result))) => Ok(result),
            Response::Replied(Err(error)) => Err(error),
            Response::NotSent => Err(Failure::Unavailable),
            Response::Unanswered | Response::Replied(Ok(_)) => Ok(Outcome::Unknown),
        }
    }
}

fn perform(
    checkout: &Checkout,
    request: &GitConflictActionRequest,
    single_stop: Option<[u8; 32]>,
    stop: &mut Option<[u8; 32]>,
) -> Result<Outcome, Failure> {
    use control::Action;
    let action = match request.action {
        GitConflictAction::Resolve { index, choice } => {
            let choice = match choice {
                GitConflictChoice::Working => Choice::Working,
                GitConflictChoice::Ours => Choice::Ours,
                GitConflictChoice::Theirs => Choice::Theirs,
                GitConflictChoice::Delete => Choice::Delete,
            };
            return match file::resolve(
                checkout,
                &request.version,
                index as usize,
                choice,
                request.token.as_deref(),
            ) {
                Ok(()) => Ok(Outcome::Completed),
                Err(file::Error::Uncertain) => Ok(Outcome::Unknown),
                Err(error) => Err(conflict::failure(error)),
            };
        }
        GitConflictAction::Continue => Action::Continue,
        GitConflictAction::Skip => Action::Skip,
        GitConflictAction::Abort => Action::Abort,
    };
    if let Some(marker) = single_stop {
        return outcome(
            keepdeck_git::operation::single::finish(checkout, &request.version, action, marker),
            stop,
        );
    }
    outcome(control::run(checkout, &request.version, action), stop)
}

fn outcome(
    result: Result<control::Outcome, control::Error>,
    stop: &mut Option<[u8; 32]>,
) -> Result<Outcome, Failure> {
    if let Ok(control::Outcome::Conflict(marker)) = result {
        *stop = marker;
    }
    result.map(to_outcome).map_err(failure)
}

fn to_outcome(value: control::Outcome) -> Outcome {
    match value {
        control::Outcome::Empty => Outcome::Empty,
        control::Outcome::Completed => Outcome::Completed,
        control::Outcome::Conflict(_) => Outcome::Conflict,
        control::Outcome::Unknown => Outcome::Unknown,
    }
}

pub(super) fn failure(error: control::Error) -> Failure {
    use control::Error;
    match error {
        Error::Changed => Failure::Stale,
        Error::Dirty => Failure::OperationDirty,
        Error::Unresolved => Failure::OperationUnresolved,
        Error::Unsupported => Failure::OperationUnsupported,
        Error::ExternalFilter => Failure::ExternalFilter,
        Error::Unavailable => Failure::Unavailable,
        Error::Busy => Failure::Busy,
    }
}

pub(super) fn take_transfer(slot: Option<Slot>, token: &str) -> Result<Transfer, Failure> {
    slot.and_then(|slot| slot.lock().unwrap().take())
        .filter(|(approved, _)| approved == token)
        .map(|(_, transfer)| transfer)
        .ok_or(Failure::Stale)
}

fn recorded(
    journal: &Journal,
    checkout: &Checkout,
    request: OperationWrite,
    slot: Option<Slot>,
) -> Result<Outcome, Failure> {
    if let OperationWrite::Start {
        id,
        plan: Approval::Integration(plan),
        ..
    } = &request
    {
        if plan.rewrite.is_some() {
            return super::rewrite::run(journal, checkout, id.clone(), plan);
        }
    }
    if !matches!(
        &request,
        OperationWrite::Conflict(GitConflictActionRequest {
            action: GitConflictAction::Resolve { .. },
            ..
        }) | OperationWrite::AcknowledgePush(_)
    ) && journal
        .rewrite_marker(checkout)
        .map_err(|_| Failure::IndexJournal)?
        .is_some()
    {
        return Err(Failure::Busy);
    }
    // Check before beginning a new receipt. While the writer is active
    // the journal deliberately withholds all observed stop matches.
    let mut single_stop = None;
    let mut previous_stop = None;
    if let OperationWrite::Conflict(request) = &request {
        if !matches!(request.action, GitConflictAction::Resolve { .. }) {
            use keepdeck_git::operation::Operation;
            let snap =
                keepdeck_git::snapshot::read_for_index(checkout).map_err(|_| Failure::Stale)?;
            if snap.version != request.version {
                return Err(Failure::Stale);
            }
            previous_stop = snap.stop;
            if matches!(
                snap.operation,
                Some(Operation::CherryPick { .. } | Operation::Revert { .. })
            ) {
                let marker = snap.stop.ok_or(Failure::OperationUnsupported)?;
                if journal.matching_stop(checkout, marker).is_none() {
                    return Err(Failure::OperationUnsupported);
                }
                single_stop = Some(marker);
            }
        }
    }
    let mut download = None;
    let pending = match &request {
        OperationWrite::AcknowledgePush(id) => {
            return journal
                .acknowledge_push(checkout, id)
                .map(|()| Outcome::Completed)
                .map_err(|_| Failure::IndexJournal);
        }
        OperationWrite::Start { id, plan, sync } => match plan {
            Approval::Fetch(plan) => {
                let Transfer::Fetch(prepared) = take_transfer(slot, &plan.token)? else {
                    return Err(Failure::Stale);
                };
                let now =
                    keepdeck_git::snapshot::read_for_index(checkout).map_err(|_| Failure::Stale)?;
                if now.version != plan.version {
                    return Err(Failure::Stale);
                }
                let receipt = prepared.receipt();
                download = Some(prepared);
                journal.begin_fetch(checkout, id.clone(), receipt, sync.clone())
            }
            Approval::Integration(plan) => {
                journal.begin_integration(checkout, id.clone(), plan, sync.clone())
            }
            Approval::Submodule(_) | Approval::Push(_) => return Err(Failure::Stale),
            Approval::Worktree(_) => return Err(Failure::WorktreeUnsupported),
            Approval::Remote(plan) => {
                journal.begin_remote(checkout, id.clone(), plan.action.operation())
            }
            Approval::Discard(plan) => return super::discard::run(checkout, plan, id, journal),
            Approval::Reset(plan) => {
                super::reset::check_storage(checkout, journal)?;
                journal.begin_reset(checkout, id.clone(), plan)
            }
            Approval::Stash(plan) => journal.begin_stash(checkout, id.clone(), plan),
            Approval::Tag(plan) => journal.begin_tag(checkout, id.clone(), plan.deleting),
            Approval::Branch(plan) => journal.begin_branch(checkout, id.clone(), plan),
        },
        OperationWrite::Conflict(request) => {
            journal.begin_conflict(checkout, request.id.clone(), request.action, previous_stop)
        }
    }
    .map_err(|_| {
        // Capturing evidence for a receipt also checks the pinned checkout.
        if checkout.verify().is_err() {
            Failure::Changed
        } else {
            Failure::IndexJournal
        }
    })?;
    let mut stop = None;
    let result = match request {
        OperationWrite::AcknowledgePush(_) => return Err(Failure::Stale),
        OperationWrite::Start {
            plan: Approval::Worktree(_) | Approval::Submodule(_) | Approval::Push(_) | Approval::Discard(_),
            ..
        } => Err(Failure::WorktreeUnsupported),
        OperationWrite::Conflict(request) => perform(checkout, &request, single_stop, &mut stop),
        OperationWrite::Start {
            plan: Approval::Fetch(_),
            ..
        } => download
            .ok_or(Failure::Stale)?
            .publish(
                checkout,
                crate::domain::sync::publication::MAX_LOST,
                |lost| {
                    journal.remember(checkout, lost).map_err(|_| {
                        keepdeck_git::operation::remote::connection::Error::Unavailable
                    })
                },
            )
            .map(to_outcome)
            .map_err(super::contact::failure),
        OperationWrite::Start {
            plan: Approval::Reset(plan),
            id,
            ..
        } => super::reset::run(checkout, &plan, &id, journal).map(to_outcome),
        OperationWrite::Start {
            plan: Approval::Stash(plan),
            ..
        } => super::stash::run(checkout, &plan).map(to_outcome),
        OperationWrite::Start {
            plan: Approval::Tag(plan),
            ..
        } => keepdeck_git::operation::tag::run(
            checkout,
            &plan.version,
            &(&plan.action).into(),
            &plan.evidence,
        )
        .map(to_outcome)
        .map_err(super::tag::failure),
        OperationWrite::Start {
            plan: Approval::Remote(plan),
            ..
        } => super::remote::run(checkout, &plan, journal).map(to_outcome),
        OperationWrite::Start {
            plan: Approval::Branch(plan),
            ..
        } => {
            let result = branch::run(
                checkout,
                &plan.version,
                &(&plan.action).into(),
                &plan.target,
                plan.reference.as_deref(),
                &plan.evidence,
            )
            .map_err(super::branch::failure);
            result.map(to_outcome)
        }
        OperationWrite::Start {
            plan: Approval::Integration(plan),
            ..
        } => outcome(super::integration::run(checkout, &plan, journal), &mut stop),
    };
    // Reaching the next conflict proves the operation advanced. A lost
    // acknowledgement leaves a Started receipt for discovery, never a retry.
    let persisted = match result {
        Ok(Outcome::Unknown) => return result,
        Ok(Outcome::Conflict) => pending.stopped(stop),
        Ok(Outcome::Empty) => pending.empty(),
        _ => pending.finish(result.is_ok()),
    };
    if persisted.is_err() {
        return Ok(Outcome::Unknown);
    }
    result
}

impl Handler {
    pub(super) fn run_operation(
        &mut self,
        events: &Events<Event>,
        key: String,
        ask: u64,
        target: GitTarget,
        generation: u64,
        request: OperationWrite,
    ) {
        let slot = if matches!(
            &request,
            OperationWrite::Start {
                plan: Approval::Fetch(_) | Approval::Push(_) | Approval::Submodule(_),
                ..
            }
        ) {
            self.plan = None;
            self.transfer.take()
        } else {
            None
        };
        let pin = self.checkout_pin(&key);
        let with_write = self.with_write.clone();
        let manage_worktree = self.manage_worktree.clone();
        let journal = self.journal.clone();
        events.spawn(async move {
            let result = supervised(move || {
                let Some(checkout) = pin.as_ref().and_then(|pin| pin.checkout.get()) else {
                    return Ok(Err(Failure::Revoked));
                };
                if let OperationWrite::Start {
                    id,
                    plan: Approval::Submodule(plan),
                    ..
                } = &request
                {
                    let Some(pin) = &pin else {
                        return Ok(Err(Failure::Revoked));
                    };
                    let ready = super::submodule::Ready::take(pin, plan, slot);
                    return Ok(ready.and_then(|ready| {
                        let child = ready.checkout().map(|child| child.layout().clone());
                        let kind = Write::Submodule {
                            parent: checkout.layout(),
                            relative: &plan.path,
                            child: child.as_ref(),
                        };
                        guarded(&with_write, &target, generation, kind, || {
                            let pending = journal
                                .begin_submodule(checkout, id.clone(), plan)
                                .map_err(|_| Failure::IndexJournal)?;
                            let result = ready.publish(checkout).map(to_outcome);
                            if matches!(result, Ok(Outcome::Unknown))
                                || pending.finish(result.is_ok()).is_err()
                            {
                                return Ok(Outcome::Unknown);
                            }
                            result
                        })
                    }));
                }
                // Lifecycle owns the reservation, repository lock and journal for worktrees.
                if let OperationWrite::Start {
                    plan: Approval::Worktree(displayed),
                    ..
                } = &request
                {
                    return Ok(super::worktree::confirmed(checkout, displayed)
                        .and_then(|plan| manage_worktree(&target, generation, &plan)));
                }
                // Reserve the exact intent under the checkout permit, but release
                // lifecycle locks before waiting on a remote peer. Publication
                // consumes immutable scratch data and rechecks the local pin.
                if let OperationWrite::Start {
                    id,
                    plan: Approval::Push(plan),
                    ..
                } = &request
                {
                    let Ok(Transfer::Push(send)) = take_transfer(slot, &plan.token) else {
                        return Ok(Err(Failure::Stale));
                    };
                    let pending = guarded(
                        &with_write,
                        &target,
                        generation,
                        Write::Shared(checkout.layout(), Default::default()),
                        || {
                            let refs = send.verify(checkout).map_err(push_failure)?;
                            journal
                                .begin_push(checkout, id.clone(), &plan.name, send.receipt(), &refs)
                                .map_err(|_| Failure::IndexJournal)
                        },
                    );
                    return Ok(pending.and_then(|pending| {
                        let outcome = match send
                            .publish(checkout, &std::sync::atomic::AtomicBool::new(false))
                        {
                            Ok(push::Outcome::Completed) => Ok(Outcome::Completed),
                            Ok(push::Outcome::Rejected) => Err(Failure::PushRejected),
                            Ok(push::Outcome::Unknown) => return Ok(Outcome::Unknown),
                            Err(err) => Err(push_failure(err)),
                        };
                        if pending.finish_push(outcome.is_ok()).is_err() {
                            return Ok(Outcome::Unknown);
                        }
                        outcome
                    }));
                }
                // Continuing or aborting can move shared refs as well as HEAD.
                let write = match &request {
                    OperationWrite::Start { plan: Approval::Discard(_), .. } => Write::Index(checkout.layout()),
                    OperationWrite::Conflict(GitConflictActionRequest {
                        action: GitConflictAction::Resolve { .. },
                        ..
                    }) => Write::Resolution(checkout.layout()),
                    OperationWrite::Start {
                        plan: Approval::Reset(plan),
                        ..
                    } => Write::Shared(checkout.layout(), plan.claim()),
                    OperationWrite::Start {
                        plan: Approval::Branch(plan),
                        ..
                    } => Write::Shared(checkout.layout(), plan.claim()),
                    OperationWrite::Start {
                        plan: Approval::Integration(plan),
                        ..
                    } if plan.rewrite.as_ref().is_some_and(|r| r.acknowledge.is_none()) => Write::Shared(
                        checkout.layout(),
                        keepdeck_lifecycle_api::BranchClaim {
                            changes_attachment: true,
                            names: vec![plan.branch.clone()],
                            ..Default::default()
                        },
                    ),
                    _ => Write::Shared(checkout.layout(), Default::default()),
                };
                Ok(guarded(&with_write, &target, generation, write, || {
                    recorded(&journal, checkout, request, slot)
                }))
            })
            .await
            .unwrap_or(Ok(Outcome::Unknown));
            Some(Event::OperationApplied { key, ask, result })
        });
    }
}
