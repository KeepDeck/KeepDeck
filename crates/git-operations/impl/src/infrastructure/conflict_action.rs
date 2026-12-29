use super::{conflict, guarded, journal::Journal, GitOperations, Handler, Response, Write};
use crate::domain::wire::{
    GitConflictAction, GitConflictActionRequest, GitConflictChoice, GitConflictOutcome as Outcome,
    GitFailure as Failure, GitTarget,
};
use crate::domain::{wire::GitStartRequest, Approval, Event, Observed, OperationWrite};
use keepdeck_fsm_runtime::{supervised, Events};
use keepdeck_git::{
    checkout::Checkout,
    conflict::{self as file, Choice},
    operation::{branch, control, start},
};

impl GitOperations {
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

fn perform(checkout: &Checkout, request: &GitConflictActionRequest) -> Result<Outcome, Failure> {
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
    outcome(control::run(checkout, &request.version, action))
}

fn outcome(result: Result<control::Outcome, control::Error>) -> Result<Outcome, Failure> {
    result.map(to_outcome).map_err(failure)
}

fn to_outcome(value: control::Outcome) -> Outcome {
    match value {
        control::Outcome::Completed => Outcome::Completed,
        control::Outcome::Conflict => Outcome::Conflict,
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
        Error::Unavailable => Failure::Unavailable,
        Error::Busy => Failure::Busy,
    }
}

fn recorded(
    journal: &Journal,
    checkout: &Checkout,
    request: OperationWrite,
    slot: Option<super::contact::Download>,
) -> Result<Outcome, Failure> {
    let mut download = None;
    let pending = match &request {
        OperationWrite::Start { id, plan } => match plan {
            Approval::Fetch(plan) => {
                let (_, prepared) = slot
                    .and_then(|slot| slot.lock().unwrap().take())
                    .filter(|(token, _)| token == &plan.token)
                    .ok_or(Failure::Stale)?;
                let now =
                    keepdeck_git::snapshot::read_for_index(checkout).map_err(|_| Failure::Stale)?;
                if now.version != plan.version {
                    return Err(Failure::Stale);
                }
                let receipt = prepared.receipt();
                download = Some(prepared);
                journal.begin_fetch(checkout, id.clone(), receipt)
            }
            Approval::Integration(plan) => journal.begin_integration(checkout, id.clone(), plan),
            Approval::Worktree(_) => return Err(Failure::WorktreeUnsupported),
            Approval::Remote(plan) => {
                journal.begin_remote(checkout, id.clone(), plan.action.operation())
            }
            Approval::Tag(plan) => journal.begin_tag(checkout, id.clone(), plan.deleting),
            Approval::Branch(plan) => journal.begin_branch(checkout, id.clone(), plan),
        },
        OperationWrite::Conflict(request) => {
            journal.begin_conflict(checkout, request.id.clone(), request.action)
        }
    }
    .map_err(|_| Failure::IndexJournal)?;
    let result = match request {
        OperationWrite::Start {
            plan: Approval::Worktree(_),
            ..
        } => Err(Failure::WorktreeUnsupported),
        OperationWrite::Conflict(request) => perform(checkout, &request),
        OperationWrite::Start {
            plan: Approval::Fetch(_),
            ..
        } => download
            .ok_or(Failure::Stale)?
            .publish(checkout)
            .map(to_outcome)
            .map_err(super::contact::failure),
        OperationWrite::Start {
            plan: Approval::Tag(plan),
            ..
        } => keepdeck_git::operation::tag::run(
            checkout, &plan.version, &(&plan.action).into(), &plan.evidence,
        ).map(to_outcome).map_err(super::tag::failure),
        OperationWrite::Start {
            plan: Approval::Remote(plan),
            ..
        } => super::remote::run(checkout, &plan).map(to_outcome),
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
        } => outcome(start::run(
            checkout,
            &plan.version,
            plan.kind.into(),
            &plan.target,
            plan.reference.as_deref(),
            &plan.as_ref().into(),
        )),
    };
    // Reaching the next conflict proves the operation advanced. A lost
    // acknowledgement leaves a Started receipt for discovery, never a retry.
    if result != Ok(Outcome::Unknown) && pending.finish(result.is_ok()).is_err() {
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
                plan: Approval::Fetch(_),
                ..
            }
        ) {
            self.plan = None;
            self.download.take()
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
                // Lifecycle owns the reservation, repository lock and journal for worktrees.
                if let OperationWrite::Start {
                    plan: Approval::Worktree(displayed),
                    ..
                } = &request
                {
                    return Ok(super::worktree::confirmed(checkout, displayed)
                        .and_then(|plan| manage_worktree(&target, generation, &plan)));
                }
                // Continuing or aborting can move shared refs as well as HEAD.
                let write = match &request {
                    OperationWrite::Conflict(GitConflictActionRequest {
                        action: GitConflictAction::Resolve { .. },
                        ..
                    }) => Write::Resolution(checkout.layout()),
                    OperationWrite::Start {
                        plan: Approval::Branch(plan),
                        ..
                    } => Write::Shared(checkout.layout(), plan.claim()),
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
