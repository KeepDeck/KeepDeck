//! A checkout has at most one candidate. A confirmation consumes it before
//! the blocking worker starts. Only the result survives for a repeated call.
use super::{comparison::sides, wire::*, Effect, Event, Observed, Selection};
use keepdeck_fsm::Owed;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Index {
    attempt: u64,
    phase: Option<Phase>,
    commit_attempt: u64,
    writing: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Phase {
    Preparing(u64),
    Ready(String),
    Applying(String, u64),
    Finished(String, Result<GitIndexOutcome, GitFailure>),
}

impl GitIndexAction {
    fn view(self) -> GitLocalView {
        match self {
            Self::Stage => GitLocalView::Working,
            Self::Unstage => GitLocalView::Staged,
        }
    }
}

impl GitIndexSelection {
    pub(crate) fn indices(&self) -> &[u32] {
        match self {
            Self::Files { indices } => indices,
            Self::Lines { index, .. } => std::slice::from_ref(index),
        }
    }
}

pub(crate) fn paths(
    changes: &[GitChange],
    request: &GitIndexRequest,
) -> Result<Vec<Vec<u8>>, GitFailure> {
    let view = request.action.view();
    let bytes = |name: &GitName| match name {
        GitName::Text(text) => text.as_bytes().to_vec(),
        GitName::Raw { bytes } => bytes.clone(),
    };
    let mut paths = BTreeSet::new();
    let mut selected = BTreeSet::new();
    for &index in request.selection.indices() {
        // Count selected rows once, even when a rename expands to two paths.
        if !selected.insert(index) {
            return Err(GitFailure::Stale);
        }
        let row = changes.get(index as usize).ok_or(GitFailure::Stale)?;
        // Validate the chosen axis, including absent stages and conflicts.
        sides(row, &view)?;
        let code = match request.action {
            GitIndexAction::Stage => row.unstaged,
            GitIndexAction::Unstage => row.staged,
        };
        // A copy reads its source for comparison but never writes it.
        if code == 'R' {
            let GitDetail::Tracked {
                movement: Some(movement),
                ..
            } = &row.detail
            else {
                return Err(GitFailure::Stale);
            };
            paths.insert(bytes(&movement.from));
        }
        paths.insert(bytes(&row.path));
    }
    Ok(paths.into_iter().collect())
}

impl Index {
    fn busy(&self) -> bool {
        self.writing.is_some()
            || matches!(
                self.phase,
                Some(Phase::Preparing(_) | Phase::Ready(_) | Phase::Applying(..))
            )
    }

    pub(super) fn begin_write(&mut self, ask: u64) -> bool {
        if self.busy() {
            return false;
        }
        self.writing = Some(ask);
        true
    }

    pub(super) fn finish_write(&mut self, ask: u64) {
        if self.writing == Some(ask) {
            self.writing = None;
        }
    }

    pub(super) fn invalidate(&mut self, cause: GitFailure, effects: &mut Vec<Effect>) {
        match &self.phase {
            Some(Phase::Preparing(ask)) => effects.push(Effect::Answer(*ask, Err(cause))),
            Some(Phase::Ready(_)) => (),
            _ => return,
        }
        self.phase = None;
        effects.push(Effect::DropIndex);
    }

    pub(super) fn ready(
        &mut self,
        ask: u64,
        result: Result<GitIndexPlan, GitFailure>,
        effects: &mut Vec<Effect>,
    ) {
        if self.phase != Some(Phase::Preparing(ask)) {
            return;
        }
        self.phase = match &result {
            Ok(plan) => Some(Phase::Ready(plan.id.clone())),
            Err(_) => {
                effects.push(Effect::DropIndex);
                None
            }
        };
        effects.push(Effect::Answer(ask, result.map(Observed::Plan)));
    }

    pub(super) fn finish(&mut self, ask: u64, result: Result<GitIndexOutcome, GitFailure>) {
        if let Some(Phase::Applying(id, running)) = &self.phase {
            if ask == *running {
                self.phase = Some(Phase::Finished(id.clone(), result));
            }
        }
    }

    pub(super) fn work(&self, owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
        if let Some(Phase::Ready(id)) = &self.phase {
            owed.after(
                std::time::Duration::from_secs(60),
                Event::ExpireIndex(id.clone()),
            )
        } else {
            owed
        }
    }

    pub(super) fn expire(&mut self, id: String, effects: &mut Vec<Effect>) {
        if self.phase == Some(Phase::Ready(id)) {
            self.invalidate(GitFailure::Stale, effects);
        }
    }
}

impl Selection {
    pub(super) fn commit(
        &mut self,
        ask: u64,
        request: GitLocalCommitRequest,
        effects: &mut Vec<Effect>,
    ) {
        if request.attempt <= self.index.commit_attempt {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        }
        // A delayed duplicate must not become eligible after a refusal.
        self.index.commit_attempt = request.attempt;
        if !self.comparison.matches(&request.version) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
        } else if !self.index.begin_write(ask) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
        } else {
            effects.push(Effect::Commit {
                ask,
                key: self.key.clone(),
                target: self.target.clone(),
                generation: self.generation,
                request: super::CommitIntent::Direct(request),
            });
        }
    }

    pub(super) fn prepare_index(
        &mut self,
        ask: u64,
        request: GitIndexRequest,
        effects: &mut Vec<Effect>,
    ) {
        let Index {
            phase,
            attempt,
            writing,
            ..
        } = &mut self.index;
        if request.attempt <= *attempt
            || request.selection.indices().is_empty()
            || !self.comparison.matches(&request.version)
        {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        }
        *attempt = request.attempt;
        if writing.is_some() || matches!(phase, Some(Phase::Applying(..) | Phase::Preparing(_))) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
            return;
        }
        let pair = match &request.selection {
            GitIndexSelection::Files { .. } => None,
            GitIndexSelection::Lines {
                index, comparison, ..
            } => {
                let Some(pair) =
                    self.comparison
                        .selected(*comparison, *index, request.action.view())
                else {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
                    return;
                };
                Some(pair)
            }
        };
        *phase = Some(Phase::Preparing(ask));
        effects.push(Effect::PrepareIndex {
            ask,
            key: self.key.clone(),
            request,
            pair,
        });
    }

    pub(super) fn decide_index(
        &mut self,
        ask: u64,
        id: String,
        decision: GitIndexDecision,
        effects: &mut Vec<Effect>,
    ) {
        use GitIndexOutcome::*;
        let result = match &self.index.phase {
            Some(Phase::Ready(active)) if *active == id => match decision {
                GitIndexDecision::Apply => {
                    self.index.phase = Some(Phase::Applying(id, ask));
                    effects.push(Effect::ApplyIndex {
                        ask,
                        key: self.key.clone(),
                        target: self.target.clone(),
                        generation: self.generation,
                    });
                    return;
                }
                GitIndexDecision::Cancel => {
                    self.index.phase = Some(Phase::Finished(id, Ok(Cancelled)));
                    effects.push(Effect::DropIndex);
                    Ok(Cancelled)
                }
                GitIndexDecision::Status => Ok(Ready),
            },
            Some(Phase::Applying(active, _)) if *active == id => Ok(Applying),
            Some(Phase::Finished(active, result)) if *active == id => *result,
            _ => Err(GitFailure::Stale),
        };
        effects.push(Effect::Answer(ask, result.map(Observed::Outcome)));
    }
}
