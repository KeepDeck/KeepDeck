//! A confirmed operation can only consume the latest displayed plan once.
use super::wire::{
    GitBranchPlan, GitBranchRequest, GitCommitPlan, GitCommitPlanRequest, GitFailure,
    GitIntegrationPlan, GitPlanRequest, GitRelation, GitStartRequest,
};
use super::wire::{
    GitContact, GitContactPurpose, GitContactRequest, GitFetchPlan, GitPushMode, GitPushPlan,
};
use super::wire::{GitRemotePlan, GitRemoteRequest, GitWorktreePlan, GitWorktreeRequest};
use super::wire::{GitStashPlan, GitStashRequest, GitTagPlan, GitTagRequest};
use super::{Effect, Observed, Reply, Selection};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Preview {
    Integration(GitPlanRequest),
    Branch(GitBranchRequest),
    Submodule(super::wire::GitSubmoduleRequest),
    Discard(super::wire::GitDiscardRequest),
    Reset(super::wire::GitResetRequest),
    Stash(GitStashRequest),
    Tag(GitTagRequest),
    Remote(GitRemoteRequest),
    Worktree(GitWorktreeRequest),
    Commit(GitCommitPlanRequest),
    Contact(GitContactRequest),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Approval {
    Fetch(Arc<GitFetchPlan>),
    Push(Arc<GitPushPlan>),
    Integration(Arc<GitIntegrationPlan>),
    Branch(Arc<GitBranchPlan>),
    Submodule(Arc<super::wire::GitSubmodulePlan>),
    Discard(Arc<super::wire::GitDiscardPlan>),
    Reset(Arc<super::wire::GitResetPlan>),
    Stash(Arc<GitStashPlan>),
    Tag(Arc<GitTagPlan>),
    Remote(Arc<GitRemotePlan>),
    Worktree(Arc<GitWorktreePlan>),
}

impl Approval {
    fn matches(&self, token: &str, selection: &super::comparison::Comparison) -> bool {
        let (expected, version) = match self {
            Self::Submodule(plan) => (&plan.token, &plan.version),
            Self::Discard(plan) => (&plan.token, &plan.version),
            Self::Reset(plan) => (&plan.token, &plan.version),
            Self::Stash(plan) => (&plan.token, &plan.version),
            Self::Tag(plan) => (&plan.token, &plan.version),
            Self::Push(plan) => (&plan.token, &plan.version),
            Self::Fetch(plan) => (&plan.token, &plan.version),
            Self::Integration(plan) => (&plan.token, &plan.version),
            Self::Worktree(plan) => (&plan.token, &plan.version),
            Self::Remote(plan) => (&plan.token, &plan.version),
            Self::Branch(plan) => (&plan.token, &plan.version),
        };
        token == expected && selection.matches(version)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Grant {
    Diverged(Arc<GitPushPlan>),
    Operation(Approval),
    Commit(Arc<GitCommitPlan>),
    Contact(Arc<GitContact>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Planner {
    attempt: u64,
    pub(super) pending: Option<u64>,
    pub(super) direct: Option<super::sync::Run>,
    grant: Option<Grant>,
    inspecting: Option<String>,
}

impl Planner {
    pub(super) fn idle(&self) -> bool {
        self.pending.is_none() && self.grant.is_none()
    }

    // A non-fast-forward comparison can authorize another inspection only.
    // Bind that request to the exact source, destination and reviewed remote tip.
    fn bind_force(&self, request: &mut Preview) -> bool {
        let Preview::Contact(contact) = request else {
            return true;
        };
        let GitContactPurpose::PublishBranch {
            branch,
            oid,
            reference,
            force: Some(lease),
        } = &mut contact.purpose
        else {
            return true;
        };
        let Some(Grant::Diverged(plan)) = &self.grant else {
            return false;
        };
        let Some(history) = &plan.history else {
            return false;
        };
        if plan.token != lease.token
            || plan.version != contact.version
            || plan.name != contact.name
            || plan.after.as_ref() != Some(oid)
            || plan.before.as_ref() != Some(&lease.expected)
            || &plan.reference != reference
            || &history.branch != branch
            || history.lost_total != history.lost.len() as u64
        {
            return false;
        }
        lease.destination.clone_from(&history.destination);
        true
    }

    pub(super) fn transfer(&self) -> Option<(&str, &str)> {
        match &self.grant {
            Some(Grant::Operation(Approval::Submodule(plan))) => plan
                .contact
                .as_deref()
                .map(|contact| (contact, plan.token.as_str())),
            Some(Grant::Operation(Approval::Fetch(plan))) => Some((&plan.contact, &plan.token)),
            Some(Grant::Diverged(plan) | Grant::Operation(Approval::Push(plan))) => {
                Some((&plan.contact, &plan.token))
            }
            _ => None,
        }
    }

    pub(super) fn stop(&mut self, reason: GitFailure, effects: &mut Vec<Effect>) {
        if self.transfer().is_some() {
            effects.push(Effect::StopPlan);
        }
        self.grant = None;
        self.inspecting = None;
        if let Some(ask) = self.pending.take() {
            effects.push(Effect::StopPlan);
            let reply = self.direct.take().map_or(Err(reason), |run| run.error(reason));
            effects.push(Effect::Answer(ask, reply));
        }
    }

    pub(super) fn finish(&mut self, ask: u64, result: &Reply) -> bool {
        if self.pending != Some(ask) {
            return false;
        }
        self.pending = None;
        self.inspecting = None;
        self.grant = match result {
            Ok(Observed::Contact(plan)) => Some(Grant::Contact(plan.clone())),
            Ok(Observed::CommitApproved(plan)) => Some(Grant::Commit(plan.clone())),
            Ok(Observed::Approved(Approval::Integration(p)))
                if p.rewrite.as_ref().map_or(p.relation == GitRelation::Current, |r| {
                    r.needs_message == Some(true)
                }) =>
            {
                None
            }
            Ok(Observed::Approved(Approval::Fetch(p))) if p.changes.is_empty() => None,
            Ok(Observed::Approved(Approval::Push(p)))
                if p.history
                    .as_ref()
                    .is_some_and(|h| h.mode == GitPushMode::Diverged) =>
            {
                Some(Grant::Diverged(p.clone()))
            }
            Ok(Observed::Approved(Approval::Reset(p))) if !p.changes => None,
            Ok(Observed::Approved(Approval::Stash(p))) if !p.conflicts.is_empty() => None,
            Ok(Observed::Approved(plan)) => Some(Grant::Operation(plan.clone())),
            _ => None,
        };
        true
    }
}

impl Selection {
    pub(super) fn plan(&mut self, ask: u64, mut request: Preview, effects: &mut Vec<Effect>) {
        // ReadPlan replaces the pinned inputs, including the local child
        // checkout. An admitted writer may still be picking them up.
        if self.index.writing() || self.planner.direct.is_some() {
            effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
            return;
        }
        let (attempt, version) = match &request {
            Preview::Integration(r) => (r.attempt, &r.version),
            Preview::Contact(r) => (r.attempt, &r.version),
            Preview::Commit(r) => (r.attempt, &r.version),
            Preview::Worktree(r) => (r.attempt, &r.version),
            Preview::Remote(r) => (r.attempt, &r.version),
            Preview::Submodule(r) => (r.attempt, &r.version),
            Preview::Discard(r) => (r.attempt, &r.version),
            Preview::Reset(r) => (r.attempt, &r.version),
            Preview::Stash(r) => (r.attempt, &r.version),
            Preview::Tag(r) => (r.attempt, &r.version),
            Preview::Branch(r) => (r.attempt, &r.version),
        };
        if attempt <= self.planner.attempt
            || !self.comparison.matches(version)
            || !self.planner.bind_force(&mut request)
        {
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

    pub(super) fn inspect_contact(&mut self, ask: u64, token: String, effects: &mut Vec<Effect>) {
        let Some(Grant::Contact(plan)) = self.planner.grant.take_if(|grant| {
            matches!(grant, Grant::Contact(p) if p.token == token && self.comparison.matches(&p.version))
        }) else {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        };
        self.planner.pending = Some(ask);
        self.planner.inspecting = Some(token);
        effects.push(Effect::InspectContact {
            inspection: super::sync::Inspection::Review,
            ask,
            key: self.key.clone(),
            target: self.target.clone(),
            generation: self.generation,
            plan,
        });
    }

    pub(super) fn cancel_contact(&mut self, token: &str, effects: &mut Vec<Effect>) {
        // Cancellation may arrive before the approval click crosses IPC.
        if self
            .planner
            .transfer()
            .is_some_and(|(contact, approval)| contact == token || approval == token)
            || self.planner.inspecting.as_deref() == Some(token)
            || matches!(&self.planner.grant, Some(Grant::Contact(p)) if p.token == token)
        {
            // Revoke the grant immediately. The worker can still be unwinding.
            self.planner.stop(GitFailure::RemoteCancelled, effects);
        }
    }

    pub(super) fn cancel_commit(&mut self, token: &str) {
        // A synchronous cancellation can overtake the asynchronous
        // publication request. Retire that grant before it reaches a writer.
        self.planner
            .grant
            .take_if(|grant| matches!(grant, Grant::Commit(plan) if plan.token == token));
    }

    pub(super) fn publish_commit(
        &mut self,
        ask: u64,
        request: GitStartRequest,
        effects: &mut Vec<Effect>,
    ) {
        if self
            .planner
            .grant
            .take_if(|grant| {
                matches!(grant, Grant::Commit(plan)
            if plan.token == request.token && self.comparison.matches(&plan.version))
            })
            .is_none()
        {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
        } else if !self.index.begin_write(ask) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
        } else {
            effects.push(Effect::Commit {
                ask,
                key: self.key.clone(),
                target: self.target.clone(),
                generation: self.generation,
                request: super::CommitIntent::Approved(request),
            });
        }
    }

    pub(super) fn start_plan(
        &mut self,
        ask: u64,
        request: GitStartRequest,
        effects: &mut Vec<Effect>,
    ) {
        let Some(Grant::Operation(plan)) = self
            .planner
            .grant
            .take_if(|grant| matches!(grant, Grant::Operation(plan) if plan.matches(&request.token, &self.comparison)))
        else {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        };
        if !self.index.begin_write(ask) {
            if matches!(
                plan,
                Approval::Fetch(_) | Approval::Push(_) | Approval::Submodule(_)
            ) {
                effects.push(Effect::StopPlan);
            }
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
