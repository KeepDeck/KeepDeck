//! Stash entries are repository-wide, while a save is bound to the local
//! rows from a single checkout observation.
use super::{content, index::failure, GitOperations, Pin, Reply};
use crate::domain::{
    stash::selected,
    wire::{
        GitFailure, GitStashAction, GitStashEntry, GitStashFile, GitStashKey, GitStashPlan,
        GitStashRequest,
    },
    Approval, Catalog, Event, Observed, Preview,
};
use keepdeck_git::{checkout::Checkout, index::stash, operation::control::Outcome};
use std::sync::{atomic::AtomicBool, Arc};
use uuid::Uuid;

impl GitOperations {
    pub async fn stashes(
        &self,
        owner: String,
        key: String,
        version: String,
    ) -> Result<Vec<GitStashEntry>, GitFailure> {
        match self
            .request(|ask| Event::Catalog {
                catalog: Catalog::Stashes { version },
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Stashes(entries) => Ok(entries),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn plan_stash(
        &self,
        owner: String,
        key: String,
        request: GitStashRequest,
    ) -> Result<Arc<GitStashPlan>, GitFailure> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Stash(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Approved(Approval::Stash(plan)) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }
}

impl From<&GitStashKey> for stash::Key {
    fn from(key: &GitStashKey) -> Self {
        Self {
            position: key.position,
            oid: key.oid.clone(),
            stamp: key.stamp,
        }
    }
}

pub(super) fn read(pin: &Pin, version: &str, cancelled: &AtomicBool) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    content::checked(checkout, cancelled, || {
        let entries = stash::list_with_cancel(checkout, version, cancelled).map_err(failure)?;
        Ok(Observed::Stashes(
            entries
                .into_iter()
                .map(|entry| GitStashEntry {
                    key: GitStashKey {
                        position: entry.key.position,
                        oid: entry.key.oid,
                        stamp: entry.key.stamp,
                    },
                    message: entry.message,
                    timestamp: entry.timestamp,
                })
                .collect(),
        ))
    })
}

fn native(action: &GitStashAction, paths: Vec<(Vec<u8>, bool)>) -> stash::Action {
    match action {
        GitStashAction::Save { message, .. } => stash::Action::Save {
            paths,
            message: message.clone(),
        },
        GitStashAction::Apply { key, index, pop } => stash::Action::Apply {
            key: key.into(),
            index: *index,
            pop: *pop,
        },
        GitStashAction::Drop { key } => stash::Action::Drop { key: key.into() },
    }
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: GitStashRequest,
    cancelled: &AtomicBool,
    local: Option<&super::comparison::Local>,
) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let plan = content::checked(checkout, cancelled, || {
        let paths = if let GitStashAction::Save { indices, .. } = &request.action {
            let local = local
                .filter(|local| local.version == request.version)
                .ok_or(GitFailure::Stale)?;
            selected(&local.changes, indices)?.into_iter().collect()
        } else {
            Vec::new()
        };
        stash::preview_with_cancel(
            checkout,
            &request.version,
            &native(&request.action, paths),
            cancelled,
        )
        .map_err(failure)
    })?;
    Ok(Observed::Approved(Approval::Stash(Arc::new(
        GitStashPlan {
            scope,
            token: Uuid::new_v4().to_string(),
            version: request.version,
            operation: request.action.planned_operation(plan.retains),
            action: request.action,
            evidence: plan.evidence,
            oid: plan.oid,
            files: plan
                .files
                .into_iter()
                .map(|file| GitStashFile {
                    path: file.path.into(),
                    base: file.base.map(Into::into),
                    index: file.index.map(Into::into),
                    working: file.working.map(Into::into),
                    untracked: file.untracked,
                })
                .collect(),
            conflicts: plan.conflicts.into_iter().map(Into::into).collect(),
            retains: plan.retains,
        },
    ))))
}

pub(super) fn run(checkout: &Checkout, plan: &GitStashPlan) -> Result<Outcome, GitFailure> {
    let paths = if matches!(plan.action, GitStashAction::Save { .. }) {
        plan.files
            .iter()
            .map(|file| (file.path.bytes().to_vec(), file.untracked))
            .collect()
    } else {
        Vec::new()
    };
    stash::run(
        checkout,
        &plan.version,
        &native(&plan.action, paths),
        &plan.evidence,
    )
    .map_err(failure)
}
