//! A confirmed operation can only consume the latest displayed plan once.
use super::wire::{GitFailure, GitIntegrationPlan, GitPlanRequest, GitRelation, GitStartRequest};
use super::{Effect, Observed, Reply, Selection};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Planner {
    attempt: u64,
    pending: Option<u64>,
    grant: Option<Arc<GitIntegrationPlan>>,
}

impl Planner {
    pub(super) fn stop(&mut self, reason: GitFailure, effects: &mut Vec<Effect>) {
        self.grant = None;
        if let Some(ask) = self.pending.take() {
            effects.push(Effect::StopPlan);
            effects.push(Effect::Answer(ask, Err(reason)));
        }
    }

    pub(super) fn finish(&mut self, ask: u64, result: &Reply) -> bool {
        if self.pending != Some(ask) {
            return false;
        }
        self.pending = None;
        if let Ok(Observed::Integration(plan)) = result {
            if plan.relation != GitRelation::Current {
                self.grant = Some(Arc::clone(plan));
            }
        }
        true
    }
}

impl Selection {
    pub(super) fn plan(&mut self, ask: u64, request: GitPlanRequest, effects: &mut Vec<Effect>) {
        if request.attempt <= self.planner.attempt || !self.comparison.matches(&request.version) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        }
        self.planner.attempt = request.attempt;
        self.planner.stop(GitFailure::Stale, effects);
        self.planner.pending = Some(ask);
        effects.push(Effect::ReadPlan {
            ask,
            key: self.key.clone(),
            request,
        });
    }

    pub(super) fn start_integration(
        &mut self,
        ask: u64,
        request: GitStartRequest,
        effects: &mut Vec<Effect>,
    ) {
        let Some(plan) = self
            .planner
            .grant
            .take_if(|plan| plan.token == request.token && self.comparison.matches(&plan.version))
        else {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        };
        if !self.index.begin_write(ask) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
            return;
        }
        effects.push(Effect::RunOperation {
            ask,
            key: self.key.clone(),
            target: self.target.clone(),
            generation: self.generation,
            request: super::OperationWrite::Start {
                id: request.id,
                plan,
            },
        });
    }
}
