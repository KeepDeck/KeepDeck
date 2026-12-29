use super::wire::{GitChange, GitDetail, GitFailure, GitStashAction, GitStashKind};
use std::collections::BTreeMap;

impl GitStashAction {
    // The preview, live activity and recovery receipt must all describe
    // what execution will do if the working image alone is restored.
    pub(crate) fn planned_operation(&self, retains: bool) -> GitStashKind {
        match self.operation() {
            GitStashKind::PopStash if retains => GitStashKind::ApplyStash,
            operation => operation,
        }
    }

    pub(crate) fn operation(&self) -> GitStashKind {
        match self {
            Self::Save { .. } => GitStashKind::SaveStash,
            Self::Apply { pop: true, .. } => GitStashKind::PopStash,
            Self::Apply { pop: false, .. } => GitStashKind::ApplyStash,
            Self::Drop { .. } => GitStashKind::DropStash,
        }
    }
}

// Bind untracked consent to the displayed row. Never split a rename
// into a saved destination and an unsaved deletion of its source.
pub(crate) fn selected(
    changes: &[GitChange],
    indices: &[u32],
) -> Result<BTreeMap<Vec<u8>, bool>, GitFailure> {
    if indices.is_empty() || indices.len() > changes.len() {
        return Err(GitFailure::Stale);
    }
    let mut paths = BTreeMap::new();
    for &i in indices {
        let row = changes.get(i as usize).ok_or(GitFailure::Stale)?;
        let untracked = match &row.detail {
            GitDetail::Untracked => true,
            GitDetail::Tracked { .. } if row.staged != 'R' && row.unstaged != 'R' => false,
            _ => return Err(GitFailure::IndexUnsupported),
        };
        if paths.insert(row.path.bytes().to_vec(), untracked).is_some() {
            return Err(GitFailure::Stale);
        }
    }
    Ok(paths)
}

#[test]
fn a_retained_pop_is_recorded_as_apply() {
    let pop = GitStashAction::Apply {
        key: super::wire::GitStashKey {
            position: 0,
            oid: "a".repeat(40),
            stamp: [0; 32],
        },
        index: false,
        pop: true,
    };
    assert_eq!(pop.planned_operation(true), GitStashKind::ApplyStash);
    assert_eq!(pop.planned_operation(false), GitStashKind::PopStash);
}
