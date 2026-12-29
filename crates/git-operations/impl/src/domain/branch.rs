use super::wire::{GitBranchAction as Action, GitBranchKind, GitBranchPlan};
use keepdeck_lifecycle_api::BranchClaim;

impl GitBranchPlan {
    pub(crate) fn operation(&self) -> GitBranchKind {
        match self.action {
            Action::Create { .. } => GitBranchKind::Create,
            Action::Restore { .. } => GitBranchKind::Restore,
            Action::Rename { .. } => GitBranchKind::Rename,
            Action::Delete => GitBranchKind::Delete,
            Action::Switch => GitBranchKind::Switch,
            Action::Detach => GitBranchKind::Detach,
        }
    }

    /// The source of a new branch is read-only. Renaming or deleting
    /// another branch must not disturb the current checkout's attachment.
    pub(crate) fn claim(&self) -> BranchClaim {
        let local = self
            .reference
            .as_deref()
            .and_then(|r| r.strip_prefix("refs/heads/"));
        let mut claim = BranchClaim::default();
        if let Action::Create { name } | Action::Restore { name } | Action::Rename { name } =
            &self.action
        {
            claim.names.push(name.clone());
        }
        if matches!(
            self.action,
            Action::Switch | Action::Rename { .. } | Action::Delete
        ) {
            claim.names.extend(local.map(str::to_owned));
        }
        claim.changes_attachment = matches!(self.action, Action::Switch | Action::Detach)
            || (matches!(self.action, Action::Rename { .. }) && local == self.branch.as_deref());
        claim
    }
}
