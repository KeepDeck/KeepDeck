use super::{comparison::Local, GitOperations, Handler, Pin, Reply, Response, Source};
use crate::domain::{comparison::partial, index::paths, wire::*, Event, Observed};
use keepdeck_fsm_runtime::{supervised, Events};
use keepdeck_git::{
    checkout::Checkout,
    index::{self, Action, Candidate, Error},
    layout::Layout,
    snapshot,
    status::Stage,
};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

type Publish<'a> = Box<dyn FnOnce() -> Result<(), GitFailure> + 'a>;
pub(super) type WithIndex =
    Arc<dyn Fn(&GitTarget, u64, &Layout, Publish<'_>) -> Result<(), GitFailure> + Send + Sync>;
pub(super) type Slot = Arc<Mutex<Option<Candidate>>>;

impl GitOperations {
    pub async fn prepare_index(
        &self,
        owner: String,
        key: String,
        request: GitIndexRequest,
    ) -> Result<GitIndexPlan, GitFailure> {
        match self
            .request(|ask| Event::PrepareIndex {
                owner,
                key,
                ask,
                request,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Plan(plan) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn decide_index(
        &self,
        owner: String,
        key: String,
        id: String,
        decision: GitIndexDecision,
    ) -> Result<GitIndexOutcome, GitFailure> {
        let response = self
            .requests
            .request(|ask| Event::DecideIndex {
                owner,
                key,
                ask,
                id,
                decision,
                roots: (self.latest)(),
            })
            .await;
        outcome(decision, response)
    }
}

fn outcome(
    decision: GitIndexDecision,
    response: Response<Reply>,
) -> Result<GitIndexOutcome, GitFailure> {
    match response {
        Response::Replied(Ok(Observed::Outcome(outcome))) => Ok(outcome),
        Response::Replied(Err(error)) => Err(error),
        // The worker can outlive the machine that admitted publication.
        Response::Unanswered if decision == GitIndexDecision::Apply => Ok(GitIndexOutcome::Unknown),
        Response::NotSent | Response::Unanswered | Response::Replied(Ok(_)) => {
            Err(GitFailure::Unavailable)
        }
    }
}

fn failure(error: Error) -> GitFailure {
    match error {
        Error::Busy => GitFailure::Busy,
        Error::Changed | Error::Invalid => GitFailure::Stale,
        Error::TooLarge => GitFailure::IndexTooLarge,
        Error::Unsupported => GitFailure::IndexUnsupported,
        Error::Unavailable => GitFailure::Unavailable,
    }
}

fn prepare(
    checkout: &Checkout,
    local: &Local,
    request: GitIndexRequest,
    pair: Option<Arc<GitComparison>>,
    slot: &Slot,
) -> Result<GitIndexPlan, GitFailure> {
    if request.version != local.version {
        return Err(GitFailure::Stale);
    }
    if request.selection.indices().len() > index::MAX_PATHS {
        return Err(GitFailure::IndexTooLarge);
    }
    let names = paths(&local.changes, &request)?;
    let action = match request.action {
        GitIndexAction::Stage => Action::Stage,
        GitIndexAction::Unstage => Action::Unstage,
    };
    let candidate = match &request.selection {
        GitIndexSelection::Files { .. } => index::prepare(checkout, action, &names),
        GitIndexSelection::Lines { index, ranges, .. } => {
            let pair = pair.as_ref().ok_or(GitFailure::Stale)?;
            let row = local
                .changes
                .get(*index as usize)
                .ok_or(GitFailure::Stale)?;
            let edit = partial::resolve(row, pair, request.action, ranges)?;
            let stage = |s: &GitStage| Stage {
                mode: s.mode,
                oid: s.oid.as_str().into(),
            };
            let [path] = names.as_slice() else {
                return Err(GitFailure::Stale);
            };
            index::prepare_partial(
                checkout,
                action,
                path,
                index::Partial {
                    index: stage(edit.index),
                    head: stage(edit.head),
                    working: edit.working.map(|text| text.as_bytes().to_vec()),
                    result: edit.result,
                },
            )
        }
    }
    .map_err(failure)?;
    // Bind the candidate to what the user saw. The candidate itself
    // verifies exact inputs again under the write lock at publication.
    let now = snapshot::read_for_index(checkout).map_err(|error| match error {
        snapshot::SnapshotError::Changed => GitFailure::Stale,
        snapshot::SnapshotError::Unavailable => GitFailure::Unavailable,
    })?;
    if now.version != request.version || candidate.changes().is_empty() {
        return Err(GitFailure::Stale);
    }
    let changes = candidate
        .changes()
        .iter()
        .map(|change| {
            if names.binary_search(&change.path).is_err() {
                return Err(GitFailure::Stale);
            }
            Ok(GitIndexChange {
                path: change.path.clone().into(),
                before: change.before.clone().map(Into::into),
                after: change.after.clone().map(Into::into),
            })
        })
        .collect::<Result<_, _>>()?;
    *slot.lock().unwrap() = Some(candidate);
    Ok(GitIndexPlan {
        id: Uuid::new_v4().to_string(),
        action: request.action,
        changes,
    })
}

impl Handler {
    fn checkout_pin(&self, key: &str) -> Option<Arc<Pin>> {
        self.pin
            .as_ref()
            .filter(|(active, _)| active == key)
            .map(|(_, pin)| pin.clone())
    }

    pub(super) fn prepare_index(
        &mut self,
        events: &Events<Event>,
        key: String,
        ask: u64,
        request: GitIndexRequest,
        pair: Option<Arc<GitComparison>>,
    ) {
        let local = self.local.clone();
        let pin = self.checkout_pin(&key);
        let latest: Source = self.latest.clone();
        // An abandoned worker owns only its own slot. It can never put a
        // candidate back after a newer preparation or a change of scope.
        let slot = Slot::default();
        self.index = Some(slot.clone());
        events.spawn(async move {
            let result = supervised(move || {
                let checkout = pin.as_ref().and_then(|pin| pin.checkout.get());
                Ok(match (checkout, local) {
                    (Some(checkout), Some(local)) => {
                        prepare(checkout, &local, request, pair, &slot)
                    }
                    _ => Err(GitFailure::Revoked),
                })
            })
            .await
            .unwrap_or(Err(GitFailure::Unavailable));
            Some(Event::Prepared {
                key,
                ask,
                roots: latest(),
                result,
            })
        });
    }

    pub(super) fn apply_index(
        &mut self,
        events: &Events<Event>,
        key: String,
        ask: u64,
        target: GitTarget,
        generation: u64,
    ) {
        let slot = self.index.take();
        let pin = self.checkout_pin(&key);
        let with_index = self.with_index.clone();
        events.spawn(async move {
            let result = supervised(move || {
                let checkout = pin.as_ref().and_then(|pin| pin.checkout.get());
                let candidate = slot.and_then(|s| s.lock().unwrap().take());
                let (Some(checkout), Some(candidate)) = (checkout, candidate) else {
                    return Ok(Err(GitFailure::Stale));
                };
                let result = with_index(
                    &target,
                    generation,
                    checkout.layout(),
                    Box::new(move || candidate.apply(checkout).map_err(failure)),
                );
                Ok(result.map(|()| GitIndexOutcome::Applied))
            })
            .await
            .unwrap_or(Ok(GitIndexOutcome::Unknown));
            Some(Event::Applied { key, ask, result })
        });
    }
}

#[test]
fn losing_the_machine_after_dispatch_cannot_be_reported_as_a_failed_write() {
    assert_eq!(
        outcome(GitIndexDecision::Apply, Response::NotSent),
        Err(GitFailure::Unavailable)
    );
    assert_eq!(
        outcome(GitIndexDecision::Apply, Response::Unanswered),
        Ok(GitIndexOutcome::Unknown)
    );
}
