use super::wire::{GitChange, GitDetail, GitFailure, GitStashAction, GitStashKind};
use std::collections::BTreeMap;

impl GitStashAction {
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
