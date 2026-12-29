use super::{conflict, guarded, journal::Journal, GitOperations, Handler, Response, Write};
use crate::domain::wire::{
    GitConflictAction, GitConflictActionRequest, GitConflictChoice, GitConflictOutcome as Outcome,
    GitFailure as Failure, GitTarget,
};
use crate::domain::{Event, Observed};
use keepdeck_fsm_runtime::{supervised, Events};
use keepdeck_git::{
    checkout::Checkout,
    conflict::{self as file, Choice},
    operation::control,
};

impl GitOperations {
    pub async fn apply_conflict(
        &self,
        owner: String,
        key: String,
        request: GitConflictActionRequest,
    ) -> Result<Outcome, Failure> {
        match self
            .requests
            .request(|ask| Event::ApplyConflict {
                ask,
                owner,
                key,
                request,
                roots: (self.latest)(),
            })
            .await
        {
            Response::Replied(Ok(Observed::ConflictResult(result))) => Ok(result),
            Response::Replied(Err(error)) => Err(error),
            Response::NotSent => Err(Failure::Unavailable),
            Response::Unanswered | Response::Replied(Ok(_)) => Ok(Outcome::Unknown),
        }
    }
}

fn perform(checkout: &Checkout, request: &GitConflictActionRequest) -> Result<Outcome, Failure> {
    use control::{Action, Error};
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
    match control::run(checkout, &request.version, action) {
        Ok(control::Outcome::Completed) => Ok(Outcome::Completed),
        Ok(control::Outcome::Conflict) => Ok(Outcome::Conflict),
        Ok(control::Outcome::Unknown) => Ok(Outcome::Unknown),
        Err(Error::Changed) => Err(Failure::Stale),
        Err(Error::Dirty) => Err(Failure::OperationDirty),
        Err(Error::Unresolved) => Err(Failure::OperationUnresolved),
        Err(Error::Unsupported) => Err(Failure::OperationUnsupported),
        Err(Error::Unavailable) => Err(Failure::Unavailable),
        Err(Error::Busy) => Err(Failure::Busy),
    }
}

fn recorded(
    journal: &Journal,
    checkout: &Checkout,
    request: GitConflictActionRequest,
) -> Result<Outcome, Failure> {
    let pending = journal
        .begin_conflict(checkout, request.id.clone(), request.action)
        .map_err(|_| Failure::IndexJournal)?;
    let result = perform(checkout, &request);
    // Reaching the next conflict proves the operation advanced. A lost
    // acknowledgement leaves a Started receipt for discovery, never a retry.
    if result != Ok(Outcome::Unknown) && pending.finish(result.is_ok()).is_err() {
        return Ok(Outcome::Unknown);
    }
    result
}

impl Handler {
    pub(super) fn apply_conflict(
        &self,
        events: &Events<Event>,
        key: String,
        ask: u64,
        target: GitTarget,
        generation: u64,
        request: GitConflictActionRequest,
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
                let write = match request.action {
                    GitConflictAction::Resolve { .. } => Write::Resolution(checkout.layout()),
                    _ => Write::Commit(checkout.layout()),
                };
                Ok(guarded(&with_write, &target, generation, write, || {
                    recorded(&journal, checkout, request)
                }))
            })
            .await
            .unwrap_or(Ok(Outcome::Unknown));
            Some(Event::ConflictApplied { key, ask, result })
        });
    }
}
