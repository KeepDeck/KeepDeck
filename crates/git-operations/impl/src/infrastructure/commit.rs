use super::{comparison, content, Pin};
use super::{guarded, journal::Journal, GitOperations, Handler, Reply, Response, Write};
use crate::domain::wire::{GitCommitResult, GitFailure, GitLocalCommitRequest, GitTarget};
use crate::domain::{
    wire::{GitAmend, GitCommitPlan, GitCommitPlanRequest, GitStartRequest},
    CommitIntent, Event, Observed, Preview,
};
use keepdeck_fsm_runtime::{supervised, Events};
use keepdeck_git::checkout::Checkout;
use keepdeck_git::commit::{self, Error};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

type ResultOfCommit = Result<GitCommitResult, GitFailure>;

impl GitOperations {
    pub async fn plan_commit(
        &self,
        owner: String,
        key: String,
        request: GitCommitPlanRequest,
    ) -> Result<Arc<GitCommitPlan>, GitFailure> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Commit(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::CommitApproved(plan) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn publish_commit(
        &self,
        owner: String,
        key: String,
        request: GitStartRequest,
    ) -> ResultOfCommit {
        outcome(
            self.requests
                .request(|ask| Event::PublishCommit {
                    ask,
                    owner,
                    key,
                    request,
                    roots: (self.latest)(),
                })
                .await,
        )
    }

    pub fn cancel_commit(&self, owner: String, key: String, token: String) {
        self.requests
            .send(Event::CancelCommit { owner, key, token });
    }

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
        Err(error) => Err(failure(error)),
    }
}

fn failure(error: Error) -> GitFailure {
    match error {
        Error::Invalid => GitFailure::CommitMessage,
        Error::Identity => GitFailure::CommitIdentity,
        Error::Hooks | Error::Unsupported => GitFailure::CommitUnsupported,
        Error::Signing => GitFailure::CommitSigning,
        Error::Cancelled => GitFailure::CommitCancelled,
        Error::Changed => GitFailure::Stale,
        Error::Busy => GitFailure::Busy,
        Error::Unavailable | Error::Uncertain => GitFailure::Unavailable,
        Error::Recording => GitFailure::IndexJournal,
    }
}

pub(super) struct Prepared {
    token: String,
    approval: commit::Approval,
    sign: bool,
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: GitCommitPlanRequest,
    cancelled: &AtomicBool,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let (plan, approval) = content::checked(checkout, cancelled, || {
        let (candidate, fingerprint) = if let Some(public) = &request.public_key {
            let socket = std::env::var_os("SSH_AUTH_SOCK").ok_or(GitFailure::CommitSigning)?;
            let key =
                commit::SigningKey::new(public, std::path::Path::new(&socket)).map_err(failure)?;
            let fingerprint = key.fingerprint().map_err(failure)?;
            (
                commit::prepare_signed(
                    checkout,
                    &request.version,
                    &request.message,
                    request.amend,
                    key,
                ),
                Some(fingerprint),
            )
        } else if request.amend {
            (
                commit::prepare_amend(checkout, &request.version, &request.message),
                None,
            )
        } else {
            return Err(GitFailure::CommitUnsupported);
        };
        let candidate = candidate.map_err(failure)?;
        let plan = GitCommitPlan {
            scope,
            token: uuid::Uuid::new_v4().to_string(),
            version: request.version,
            fingerprint,
            tree: candidate.tree().to_owned(),
            amend: candidate.amend().map(|a| GitAmend {
                replaced: a.replaced.clone(),
                parents: a.parents.clone(),
                published: a.published,
            }),
        };
        Ok((plan, candidate.into_approval().map_err(failure)?))
    })?;
    let mut slot = pin.commit.lock().unwrap();
    if cancelled.load(Ordering::Acquire) {
        return Err(GitFailure::Stale);
    }
    *slot = Some(Prepared {
        token: plan.token.clone(),
        approval,
        sign: plan.fingerprint.is_some(),
    });
    Ok(Observed::CommitApproved(Arc::new(plan)))
}

fn publish(
    checkout: &Checkout,
    id: String,
    candidate: commit::Candidate,
    cancelled: &AtomicBool,
    journal: &Journal,
) -> ResultOfCommit {
    if journal
        .rewrite_marker(checkout)
        .map_err(|_| GitFailure::IndexJournal)?
        .is_some()
    {
        return Err(GitFailure::Busy);
    }
    let mut pending = None;
    let result = candidate.apply_cancellable(checkout, cancelled, |prepared| {
        pending = Some(journal.begin_commit(checkout, id, prepared)?);
        Ok(())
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
    pub(super) fn cancel_commit(&mut self, token: &str) {
        self.publishing.take_if(|(active, _)| active.as_str() == token);
        if let Some((_, pin)) = &self.pin {
            pin.commit.lock().unwrap().take_if(|p| p.token == token);
        }
    }

    pub(super) fn commit(
        &mut self,
        events: &Events<Event>,
        key: String,
        ask: u64,
        target: GitTarget,
        generation: u64,
        request: CommitIntent,
    ) {
        let pin = self.checkout_pin(&key);
        let mut stop = Arc::new(AtomicBool::new(false));
        let prepared = match &request {
            CommitIntent::Direct(_) => None,
            CommitIntent::Approved(start) => {
                let pending = comparison::Pending::default();
                stop = pending.0.clone();
                self.publishing = Some((start.token.clone(), pending));
                pin.as_ref().and_then(|pin| {
                    pin.commit
                        .lock()
                        .unwrap()
                        .take_if(|p| p.token == start.token)
                })
            }
        };
        let with_write = self.with_write.clone();
        let journal = self.journal.clone();
        events.spawn(async move {
            let result = supervised(move || {
                let Some(checkout) = pin.as_ref().and_then(|pin| pin.checkout.get()) else {
                    return Ok(Err(GitFailure::Revoked));
                };
                // The SSH agent can wait for user presence. Never hold the repository
                // lock while waiting. The guarded apply rechecks all captured inputs.
                let (id, candidate) = match request {
                    CommitIntent::Direct(r) => {
                        (r.id, commit::prepare(checkout, &r.version, &r.message))
                    }
                    CommitIntent::Approved(r) => {
                        let Some(p) = prepared else {
                            return Ok(Err(GitFailure::Stale));
                        };
                        (
                            r.id,
                            p.approval.resume(checkout).and_then(|candidate| {
                                if p.sign {
                                    candidate.sign(checkout, &stop)
                                } else {
                                    Ok(candidate)
                                }
                            }),
                        )
                    }
                };
                let candidate = match candidate {
                    Ok(candidate) => candidate,
                    Err(error) => return Ok(Err(failure(error))),
                };
                Ok(guarded(
                    &with_write,
                    &target,
                    generation,
                    Write::Shared(checkout.layout(), Default::default()),
                    || publish(checkout, id, candidate, &stop, &journal),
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
