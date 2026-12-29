use super::{
    comparison::Local, journal::Journal, GitOperations, Handler, Pin, Reply, Response, Source,
};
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

type Published = Result<GitIndexOutcome, GitFailure>;
type Publish<'a> = Box<dyn FnOnce() -> Published + 'a>;
pub(super) type WithIndex =
    Arc<dyn Fn(&GitTarget, u64, &Layout, Publish<'_>) -> Published + Send + Sync>;
pub(super) type Slot = Arc<Mutex<Option<Prepared>>>;

// Keep the receipt with the exact candidate the machine admits. In particular
// a rename can edit two paths while representing one selected file.
pub(super) struct Prepared {
    candidate: Candidate,
    id: String,
    action: GitIndexAction,
    count: u32,
    lines: bool,
}

impl Prepared {
    fn publish(mut self, checkout: &Checkout, journal: &Journal) -> Published {
        checkout.verify().map_err(|_| GitFailure::Stale)?;
        let before = self.candidate.evidence().map_err(failure)?;
        let mut pending = journal
            .begin(
                checkout,
                before,
                self.id,
                self.action,
                self.count,
                self.lines,
            )
            .map_err(|_| GitFailure::IndexJournal)?;
        let mut failed_recording = false;
        let result = self.candidate.apply_recorded(checkout, |digest| {
            pending.prepared(digest).map_err(|_| {
                failed_recording = true;
                Error::Unavailable
            })
        });
        // After rename even a storage failure cannot establish that the
        // old index survived. Leave the last durable evidence for recovery.
        if result == Err(Error::Uncertain) {
            return Ok(GitIndexOutcome::Unknown);
        }
        let recorded = pending.finish(result.is_ok());
        match result {
            Ok(()) if recorded.is_err() => Ok(GitIndexOutcome::Unknown),
            Ok(()) => Ok(GitIndexOutcome::Applied),
            Err(_) if failed_recording => Err(GitFailure::IndexJournal),
            Err(error) => Err(failure(error)),
        }
    }
}

/// Observe once at discovery, never for a background status refresh.
/// An unreadable journal must not take away the user's read-only view.
pub(super) fn recover(checkout: &Checkout, journal: &Journal) -> Option<GitIndexRecovery> {
    use crate::domain::journal::Comparison;
    use GitIndexStatus::*;
    let record = match journal.latest(checkout) {
        Ok(record) => record?,
        Err(_) => return Some(GitIndexRecovery::Unavailable),
    };
    let status = match record.outcome() {
        Some(true) => Applied,
        Some(false) => Failed,
        None => match index::evidence(checkout) {
            Ok(now) => match record.compare(now.context, now.index) {
                Comparison::Before => Before,
                Comparison::After => After,
                Comparison::Diverged => Diverged,
            },
            Err(_) => Unknown,
        },
    };
    Some(GitIndexRecovery::Receipt {
        id: record.id,
        at: record.at,
        action: record.action,
        count: record.count,
        lines: record.lines,
        status,
    })
}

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
        Error::Unavailable | Error::Uncertain => GitFailure::Unavailable,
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
    // Both selections have been validated and bounded by now.
    let (count, lines) = match &request.selection {
        GitIndexSelection::Files { indices } => (indices.len() as u32, false),
        GitIndexSelection::Lines { ranges, .. } => {
            (ranges.iter().map(|r| r.end - r.start).sum(), true)
        }
    };
    let id = Uuid::new_v4().to_string();
    *slot.lock().unwrap() = Some(Prepared {
        candidate,
        id: id.clone(),
        action: request.action,
        count,
        lines,
    });
    Ok(GitIndexPlan {
        id,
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
        let journal = self.journal.clone();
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
                    Box::new(move || candidate.publish(checkout, &journal)),
                );
                Ok(result)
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
