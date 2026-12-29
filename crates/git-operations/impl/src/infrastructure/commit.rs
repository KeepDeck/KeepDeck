use super::{guarded, journal::Journal, GitOperations, Handler, Reply, Response, Write};
use crate::domain::wire::{GitCommitResult, GitFailure, GitLocalCommitRequest, GitTarget};
use crate::domain::{Event, Observed};
use keepdeck_fsm_runtime::{supervised, Events};
use keepdeck_git::checkout::Checkout;
use keepdeck_git::commit::{self, Error};

type ResultOfCommit = Result<GitCommitResult, GitFailure>;

impl GitOperations {
    pub async fn commit(
        &self,
        owner: String,
        key: String,
        request: GitLocalCommitRequest,
    ) -> ResultOfCommit {
        let response = self
            .requests
            .request(|ask| Event::Commit {
                ask,
                owner,
                key,
                roots: (self.latest)(),
                request,
            })
            .await;
        outcome(response)
    }
}

fn outcome(response: Response<Reply>) -> ResultOfCommit {
    match response {
        Response::Replied(Ok(Observed::CommitResult(result))) => Ok(result),
        Response::Replied(Err(error)) => Err(error),
        Response::NotSent => Err(GitFailure::Unavailable),
        // Once dispatched the ref transaction may outlive the caller.
        Response::Unanswered | Response::Replied(Ok(_)) => Ok(GitCommitResult::Unknown),
    }
}

fn result_of_publication(result: Result<String, Error>) -> ResultOfCommit {
    match result {
        Ok(oid) => Ok(GitCommitResult::Committed { oid }),
        Err(Error::Uncertain) => Ok(GitCommitResult::Unknown),
        Err(Error::Invalid) => Err(GitFailure::CommitMessage),
        Err(Error::Identity) => Err(GitFailure::CommitIdentity),
        Err(Error::Hooks | Error::Signing | Error::Unsupported) => {
            Err(GitFailure::CommitUnsupported)
        }
        Err(Error::Changed) => Err(GitFailure::Stale),
        Err(Error::Busy) => Err(GitFailure::Busy),
        Err(Error::Unavailable) => Err(GitFailure::Unavailable),
        Err(Error::Recording) => Err(GitFailure::IndexJournal),
    }
}

fn publish(
    checkout: &Checkout,
    request: GitLocalCommitRequest,
    journal: &Journal,
) -> ResultOfCommit {
    let mut pending = None;
    let result =
        commit::prepare(checkout, &request.version, &request.message).and_then(|candidate| {
            candidate.apply(checkout, |prepared| {
                pending = Some(journal.begin_commit(checkout, request.id, prepared)?);
                Ok(())
            })
        });
    if let Some(record) = pending {
        if result == Err(Error::Uncertain) {
            return Ok(GitCommitResult::Unknown);
        }
        if record.finish(result.is_ok()).is_err() && result.is_ok() {
            return Ok(GitCommitResult::Unknown);
        }
    }
    result_of_publication(result)
}

impl Handler {
    pub(super) fn commit(
        &self,
        events: &Events<Event>,
        key: String,
        ask: u64,
        target: GitTarget,
        generation: u64,
        request: GitLocalCommitRequest,
    ) {
        let pin = self.checkout_pin(&key);
        let with_write = self.with_write.clone();
        let journal = self.journal.clone();
        events.spawn(async move {
            let result = supervised(move || {
                let Some(checkout) = pin.as_ref().and_then(|pin| pin.checkout.get()) else {
                    return Ok(Err(GitFailure::Revoked));
                };
                Ok(guarded(
                    &with_write,
                    &target,
                    generation,
                    Write::Shared(checkout.layout(), Default::default()),
                    || publish(checkout, request, &journal),
                ))
            })
            .await
            .unwrap_or(Ok(GitCommitResult::Unknown));
            Some(Event::Committed { key, ask, result })
        });
    }
}

#[test]
fn commit_uncertainty_is_not_a_refusal() {
    assert_eq!(outcome(Response::NotSent), Err(GitFailure::Unavailable));
    assert_eq!(outcome(Response::Unanswered), Ok(GitCommitResult::Unknown));
    assert_eq!(
        result_of_publication(Err(Error::Uncertain)),
        Ok(GitCommitResult::Unknown)
    );
}
