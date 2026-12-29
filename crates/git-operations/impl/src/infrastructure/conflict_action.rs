use super::{conflict, guarded, journal::Journal, GitOperations, Handler, Response, Write};
use crate::domain::wire::{
    GitConflictAction, GitConflictActionRequest, GitConflictChoice, GitConflictOutcome as Outcome,
    GitFailure as Failure, GitTarget,
};
use crate::domain::{wire::GitStartRequest, Event, Observed, OperationWrite};
use keepdeck_fsm_runtime::{supervised, Events};
use keepdeck_git::{
    checkout::Checkout,
    conflict::{self as file, Choice},
    operation::{control, start},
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

    pub async fn start_integration(
        &self,
        owner: String,
        key: String,
        request: GitStartRequest,
    ) -> Result<Outcome, Failure> {
        self.operation(|ask| Event::StartIntegration {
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
    match result {
        Ok(control::Outcome::Completed) => Ok(Outcome::Completed),
        Ok(control::Outcome::Conflict) => Ok(Outcome::Conflict),
        Ok(control::Outcome::Unknown) => Ok(Outcome::Unknown),
        Err(error) => Err(failure(error)),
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
) -> Result<Outcome, Failure> {
    let pending = match &request {
        OperationWrite::Start { id, plan } => journal.begin_integration(checkout, id.clone(), plan),
        OperationWrite::Conflict(request) => {
            journal.begin_conflict(checkout, request.id.clone(), request.action)
        }
    }
    .map_err(|_| Failure::IndexJournal)?;
    let result = match request {
        OperationWrite::Conflict(request) => perform(checkout, &request),
        OperationWrite::Start { plan, .. } => outcome(start::run(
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
        &self,
        events: &Events<Event>,
        key: String,
        ask: u64,
        target: GitTarget,
        generation: u64,
        request: OperationWrite,
    ) {
        let pin = self.checkout_pin(&key);
        let with_write = self.with_write.clone();
        let journal = self.journal.clone();
        events.spawn(async move {
            let result = supervised(move || {
                let Some(checkout) = pin.as_ref().and_then(|pin| pin.checkout.get()) else {
                    return Ok(Err(Failure::Revoked));
                };
                // Continuing or aborting can move shared refs as well as HEAD.
                let write = match &request {
                    OperationWrite::Conflict(GitConflictActionRequest {
                        action: GitConflictAction::Resolve { .. },
                        ..
                    }) => Write::Resolution(checkout.layout()),
                    _ => Write::Commit(checkout.layout()),
                };
                Ok(guarded(&with_write, &target, generation, write, || {
                    recorded(&journal, checkout, request)
                }))
            })
            .await
            .unwrap_or(Ok(Outcome::Unknown));
            Some(Event::OperationApplied { key, ask, result })
        });
    }
}
