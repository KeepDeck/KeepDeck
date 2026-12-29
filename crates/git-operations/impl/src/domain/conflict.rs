//! One current conflict per checkout. A reread issues a fresh grant even
//! when the underlying file has the same content stamp.
use super::wire::{
    GitConflictAction, GitConflictActionRequest, GitConflictRequest, GitFailure,
    GitResolutionRequest,
};
use super::{Effect, Observed, Reply, Selection};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Conflict {
    attempt: u64,
    action_attempt: u64,
    pending: Option<u64>,
    grant: Option<Grant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Grant {
    index: u32,
    token: String,
    stamp: String,
}

impl Conflict {
    pub(super) fn stop(&mut self, reason: GitFailure, effects: &mut Vec<Effect>) {
        self.grant = None;
        if let Some(ask) = self.pending.take() {
            effects.push(Effect::StopConflict);
            effects.push(Effect::Answer(ask, Err(reason)));
        }
    }

    pub(super) fn finish(&mut self, ask: u64, result: &Reply) -> bool {
        if self.pending != Some(ask) {
            return false;
        }
        self.pending = None;
        if let Ok(Observed::Conflict { file, stamp }) = result {
            self.grant = Some(Grant {
                index: file.index,
                token: file.token.clone(),
                stamp: stamp.clone(),
            });
        }
        true
    }
}

impl Selection {
    pub(super) fn open_conflict(
        &mut self,
        ask: u64,
        request: GitConflictRequest,
        effects: &mut Vec<Effect>,
    ) {
        if request.attempt <= self.conflict.attempt || !self.comparison.matches(&request.version) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        }
        self.conflict.attempt = request.attempt;
        self.conflict.stop(GitFailure::Stale, effects);
        effects.push(Effect::ReadConflict {
            ask,
            key: self.key.clone(),
            request,
        });
        self.conflict.pending = Some(ask);
    }

    pub(super) fn apply_conflict(
        &mut self,
        ask: u64,
        mut request: GitConflictActionRequest,
        effects: &mut Vec<Effect>,
    ) {
        let stale = || Effect::Answer(ask, Err(GitFailure::Stale));
        if request.attempt <= self.conflict.action_attempt {
            effects.push(stale());
            return;
        }
        self.conflict.action_attempt = request.attempt;
        if !self.comparison.matches(&request.version) {
            effects.push(stale());
            return;
        }
        // Only text reads grant a content stamp. A whole-file choice for
        // unsupported content still requires a fresh native snapshot.
        if let GitConflictAction::Resolve { index, .. } = request.action {
            if request.token.is_none()
                && self
                    .conflict
                    .grant
                    .as_ref()
                    .is_some_and(|grant| grant.index == index)
            {
                effects.push(stale());
                return;
            }
        }
        if let Some(token) = request.token.take() {
            let Some(grant) = self.conflict.grant.take_if(|grant| {
                matches!(request.action, GitConflictAction::Resolve { index, .. } if index == grant.index)
                    && grant.token == token
            }) else {
                effects.push(stale());
                return;
            };
            request.token = Some(grant.stamp);
        }
        if !self.index.begin_write(ask) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
            return;
        }
        self.conflict.stop(GitFailure::Stale, effects);
        effects.push(Effect::RunOperation {
            ask,
            key: self.key.clone(),
            target: self.target.clone(),
            generation: self.generation,
            request: super::OperationWrite::Conflict(request),
        });
    }

    pub(super) fn save_resolution(
        &mut self,
        ask: u64,
        mut request: GitResolutionRequest,
        effects: &mut Vec<Effect>,
    ) {
        let Some(grant) = self.conflict.grant.take_if(|grant| {
            self.comparison.matches(&request.version)
                && grant.index == request.index
                && grant.token == request.token
        }) else {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        };
        // Consume before dispatch. The worker needs the Git stamp, never
        // a caller-supplied path or an independently chosen file identity.
        request.token = grant.stamp;
        if !self.index.begin_write(ask) {
            effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
            return;
        }
        effects.push(Effect::SaveResolution {
            ask,
            key: self.key.clone(),
            target: self.target.clone(),
            generation: self.generation,
            request,
        });
    }
}
