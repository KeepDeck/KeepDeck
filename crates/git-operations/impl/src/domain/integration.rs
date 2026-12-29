//! A confirmed operation can only consume the latest displayed plan once.
use super::wire::{
    GitBranchPlan, GitBranchRequest, GitFailure, GitIntegrationPlan, GitPlanRequest, GitRelation,
    GitStartRequest,
};
use super::wire::{GitRemotePlan, GitRemoteRequest, GitWorktreePlan, GitWorktreeRequest};
use super::{Effect, Observed, Reply, Selection};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Preview {
    Integration(GitPlanRequest),
    Branch(GitBranchRequest),
    Remote(GitRemoteRequest),
    Worktree(GitWorktreeRequest),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Approval {
    Integration(Arc<GitIntegrationPlan>),
    Branch(Arc<GitBranchPlan>),
    Remote(Arc<GitRemotePlan>),
    Worktree(Arc<GitWorktreePlan>),
}

impl Approval {
    fn matches(&self, token: &str, selection: &super::comparison::Comparison) -> bool {
        let (expected, version) = match self {
            Self::Integration(plan) => (&plan.token, &plan.version),
            Self::Worktree(plan) => (&plan.token, &plan.version),
            Self::Remote(plan) => (&plan.token, &plan.version),
            Self::Branch(plan) => (&plan.token, &plan.version),
        };
        token == expected && selection.matches(version)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Planner {
    attempt: u64,
    pending: Option<u64>,
    grant: Option<Approval>,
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
        if let Ok(Observed::Approved(plan)) = result {
            if !matches!(plan, Approval::Integration(p) if p.relation == GitRelation::Current) {
                self.grant = Some(plan.clone());
            }
        }
        true
    }
}

impl Selection {
    pub(super) fn plan(&mut self, ask: u64, request: Preview, effects: &mut Vec<Effect>) {
        let (attempt, version) = match &request {
            Preview::Integration(r) => (r.attempt, &r.version),
            Preview::Worktree(r) => (r.attempt, &r.version),
            Preview::Remote(r) => (r.attempt, &r.version),
            Preview::Branch(r) => (r.attempt, &r.version),
        };
        if attempt <= self.planner.attempt || !self.comparison.matches(version) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        }
        self.planner.attempt = attempt;
        self.planner.stop(GitFailure::Stale, effects);
        self.planner.pending = Some(ask);
        effects.push(Effect::ReadPlan {
            ask,
            key: self.key.clone(),
            request,
        });
    }

    pub(super) fn start_plan(
        &mut self,
        ask: u64,
        request: GitStartRequest,
        effects: &mut Vec<Effect>,
    ) {
        let Some(plan) = self
            .planner
            .grant
            .take_if(|plan| plan.matches(&request.token, &self.comparison))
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
