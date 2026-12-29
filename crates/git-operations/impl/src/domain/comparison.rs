//! Resolve a row of the accepted status before reading either side.
//! X and Y can describe different moves and even different files.
mod edits;
pub(crate) mod partial;

use super::wire::GitComparison;
use super::wire::{
    GitChange, GitConflictSide, GitDetail, GitFailure, GitLocalRequest, GitLocalView, GitName,
    GitStage,
};
use super::{Effect, Observed, Reply};
use std::sync::Arc;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Side<'a> {
    Blob(&'a GitName, &'a GitStage),
    Working(&'a GitName, Option<u32>),
}

type Pair<'a> = (Option<Side<'a>>, Option<Side<'a>>);

pub(crate) fn sides<'a>(
    change: &'a GitChange,
    view: &GitLocalView,
) -> Result<Pair<'a>, GitFailure> {
    let path = &change.path;
    let working = |mode: u32| (mode != 0).then_some(Side::Working(path, Some(mode)));
    let pair = match (&change.detail, view) {
        (GitDetail::Untracked, GitLocalView::Working) => (None, Some(Side::Working(path, None))),
        (
            GitDetail::Tracked {
                head,
                index,
                movement,
                worktree_mode,
                ..
            },
            GitLocalView::Staged | GitLocalView::Working,
        ) => {
            let staged = matches!(view, GitLocalView::Staged);
            let code = if staged {
                change.staged
            } else {
                change.unstaged
            };
            let old = match code {
                'R' | 'C' => {
                    &movement
                        .as_ref()
                        .filter(|m| m.code == code)
                        .ok_or(GitFailure::Unavailable)?
                        .from
                }
                'A' | 'D' | 'M' | 'T' => path,
                _ => return Err(GitFailure::Stale),
            };
            // DR/DC can carry a nonzero index stage from the other axis.
            let before = if code == 'A' {
                None
            } else {
                blob(old, if staged { head } else { index })
            };
            let after = if code == 'D' {
                None
            } else if staged {
                blob(path, index)
            } else {
                working(*worktree_mode)
            };
            (before, after)
        }
        (
            GitDetail::Unmerged {
                base,
                ours,
                theirs,
                worktree_mode,
                ..
            },
            GitLocalView::Conflict { before, after },
        ) if before != after => {
            let stage = |side: &GitConflictSide| match side {
                GitConflictSide::Base => blob(path, base),
                GitConflictSide::Ours => blob(path, ours),
                GitConflictSide::Theirs => blob(path, theirs),
                GitConflictSide::Working => working(*worktree_mode),
            };
            // In a modify/delete conflict the working file can also have
            // been removed before staging. Both selected sides then lack it.
            return Ok((stage(before), stage(after)));
        }
        _ => return Err(GitFailure::Stale),
    };
    if pair == (None, None) {
        return Err(GitFailure::Stale);
    }
    Ok(pair)
}

fn blob<'a>(path: &'a GitName, stage: &'a GitStage) -> Option<Side<'a>> {
    (stage.mode != 0).then_some(Side::Blob(path, stage))
}

/// The attempt survives a version round trip. Only one file can own the view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Comparison {
    version: Option<String>,
    attempt: u64,
    cancelled_through: u64,
    pending: Option<(u64, u32, GitLocalView)>,
    // Share one bounded text pair with the reply. A newer read replaces it.
    accepted: Option<(u32, GitLocalView, Arc<GitComparison>)>,
}

impl Comparison {
    pub(super) fn matches(&self, version: &str) -> bool {
        self.version.as_deref() == Some(version)
    }

    pub(super) fn accept(&mut self, key: &str, version: &str, effects: &mut Vec<Effect>) {
        if !self.matches(version) {
            self.stop(GitFailure::Stale, effects);
            self.version = Some(version.to_owned());
        }
        effects.push(Effect::AcceptLocal(key.to_owned()));
    }

    pub(super) fn request(
        &mut self,
        key: String,
        ask: u64,
        request: GitLocalRequest,
        effects: &mut Vec<Effect>,
    ) {
        if !self.matches(&request.version)
            || request.attempt <= self.attempt.max(self.cancelled_through)
        {
            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
            return;
        }
        self.stop(GitFailure::Stale, effects);
        self.attempt = request.attempt;
        self.pending = Some((ask, request.index, request.view.clone()));
        effects.push(Effect::ReadComparison { ask, key, request });
    }

    pub(super) fn cancel(&mut self, attempt: u64, effects: &mut Vec<Effect>) {
        // A cancellation can overtake its read. Keep it separate from
        // the attempt owning the current grant and pending worker.
        self.cancelled_through = self.cancelled_through.max(attempt);
        if self.attempt == attempt {
            self.stop(GitFailure::Stale, effects);
        }
    }

    pub(super) fn stop(&mut self, cause: GitFailure, effects: &mut Vec<Effect>) {
        self.accepted = None;
        if let Some((ask, _, _)) = self.pending.take() {
            effects.push(Effect::StopComparison);
            effects.push(Effect::Answer(ask, Err(cause)));
        }
    }

    pub(super) fn finish(&mut self, ask: u64, result: &Reply) -> bool {
        let Some((_, index, view)) = self.pending.take_if(|pending| pending.0 == ask) else {
            return false;
        };
        if let Ok(Observed::LocalComparison(pair)) = result {
            if !matches!(view, GitLocalView::Conflict { .. })
                && pair.edits.as_ref().is_some_and(|edits| !edits.is_empty())
            {
                self.accepted = Some((index, view, pair.clone()));
            }
        }
        true
    }

    pub(super) fn selected(
        &self,
        attempt: u64,
        index: u32,
        view: GitLocalView,
    ) -> Option<Arc<GitComparison>> {
        let (row, axis, pair) = self.accepted.as_ref()?;
        (self.attempt == attempt && *row == index && *axis == view).then(|| pair.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::wire::GitMovement;

    #[test]
    fn deleting_the_working_copy_can_match_a_missing_conflict_stage() {
        let missing = GitStage {
            mode: 0,
            oid: "0".repeat(40),
        };
        let change = GitChange {
            path: GitName::Text("deleted".into()),
            staged: 'U',
            unstaged: 'D',
            detail: GitDetail::Unmerged {
                base: GitStage {
                    mode: 0o100644,
                    oid: "a".repeat(40),
                },
                ours: GitStage {
                    mode: 0o100644,
                    oid: "b".repeat(40),
                },
                theirs: missing,
                sub: "N...".into(),
                worktree_mode: 0,
            },
        };
        let view = GitLocalView::Conflict {
            before: GitConflictSide::Theirs,
            after: GitConflictSide::Working,
        };
        assert_eq!(sides(&change, &view), Ok((None, None)));
    }

    #[test]
    fn staged_deletion_keeps_the_index_source_exclusive_to_the_working_move() {
        for code in ['R', 'C'] {
            let change = GitChange {
                path: GitName::Text("destination".into()),
                staged: 'D',
                unstaged: code,
                detail: GitDetail::Tracked {
                    head: GitStage {
                        mode: 0o100644,
                        oid: "deleted".into(),
                    },
                    index: GitStage {
                        mode: 0o100644,
                        oid: "source".into(),
                    },
                    sub: "N...".into(),
                    worktree_mode: 0o100644,
                    movement: Some(GitMovement {
                        from: GitName::Text("original".into()),
                        code,
                        score: 100,
                    }),
                },
            };
            let (before, after) = sides(&change, &GitLocalView::Staged).unwrap();
            assert!(
                matches!(before,Some(Side::Blob(path,stage)) if path == &change.path && stage.oid == "deleted")
            );
            assert_eq!(after, None);
            let (before, after) = sides(&change, &GitLocalView::Working).unwrap();
            assert!(
                matches!(before,Some(Side::Blob(GitName::Text(path),stage)) if path == "original" && stage.oid == "source")
            );
            assert!(matches!(after, Some(Side::Working(path,_)) if path == &change.path));
        }
    }

    #[test]
    fn a_late_reply_cannot_finish_the_new_selection_after_a_version_round_trip() {
        let mut state = Comparison::default();
        let mut effects = vec![];
        let request = |attempt| GitLocalRequest {
            version: "v".into(),
            index: 0,
            view: GitLocalView::Working,
            attempt,
        };
        state.accept("key", "v", &mut effects);
        state.request("key".into(), 1, request(2), &mut effects);
        effects.clear();
        state.accept("key", "w", &mut effects);
        assert!(matches!(
            effects.as_slice(),
            [
                Effect::StopComparison,
                Effect::Answer(1, Err(GitFailure::Stale)),
                Effect::AcceptLocal(_)
            ]
        ));
        state.accept("key", "v", &mut effects);
        state.request("key".into(), 2, request(3), &mut effects);
        state.request("key".into(), 3, request(1), &mut effects);
        assert!(!state.finish(1, &Err(GitFailure::Stale)));
        assert!(state.finish(2, &Err(GitFailure::Stale)));
    }
}
