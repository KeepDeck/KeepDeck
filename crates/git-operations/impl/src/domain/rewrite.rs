//! The approved sequence is a complete permutation. The page never supplies
//! revision expressions, executable instructions or a pre-grouped result.
use super::wire::{
    GitFailure, GitRewriteAction as Action, GitRewriteGroup, GitRewritePlan, GitRewriteStep,
};
use std::collections::BTreeMap;

const MAX_MESSAGE: usize = 64 * 1024;
const MAX_MESSAGES: usize = 512 * 1024;

fn check_message(text: &str) -> Result<(), GitFailure> {
    if text.trim().is_empty() || text.contains('\0') || text.len() > MAX_MESSAGE {
        return Err(GitFailure::CommitMessage);
    }
    Ok(())
}

pub(crate) fn arrange<'a>(
    originals: impl Iterator<Item = (&'a str, &'a str)>,
    steps: Option<Vec<GitRewriteStep>>,
) -> Result<GitRewritePlan, GitFailure> {
    let invalid = GitFailure::OperationUnsupported;
    let originals: Vec<_> = originals.collect();
    let initial = steps.is_none();
    let steps = steps.unwrap_or_else(|| {
        originals
            .iter()
            .map(|(oid, _)| GitRewriteStep {
                oid: (*oid).into(),
                action: Action::Pick,
                message: None,
            })
            .collect()
    });
    if originals.is_empty() || originals.len() != steps.len() {
        return Err(invalid);
    }
    let mut remaining: BTreeMap<_, _> = originals.into_iter().collect();
    let mut groups = Vec::<GitRewriteGroup>::new();
    let mut size = 0;
    for step in &steps {
        let text = remaining.remove(step.oid.as_str()).ok_or(invalid)?;
        if let Some(message) = &step.message {
            size += message.len();
            check_message(message)?;
            if size > MAX_MESSAGES {
                return Err(GitFailure::CommitMessage);
            }
            if matches!(step.action, Action::Drop | Action::Fixup) {
                return Err(invalid);
            }
        }
        match step.action {
            Action::Drop => continue,
            Action::Pick | Action::Edit => groups.push(GitRewriteGroup {
                members: vec![step.oid.clone()],
                message: step.message.as_deref().unwrap_or(text).to_owned(),
            }),
            Action::Squash | Action::Fixup => {
                let group = groups.last_mut().ok_or(invalid)?;
                group.members.push(step.oid.clone());
                if step.action == Action::Squash {
                    group.message = step.message.clone().unwrap_or_else(|| {
                        format!("{}\n\n{}", group.message.trim_end_matches('\n'), text)
                    });
                }
            }
        }
        if !initial
            && groups
                .last()
                .is_some_and(|group| group.message.len() > MAX_MESSAGE)
        {
            return Err(GitFailure::CommitMessage);
        }
    }
    if groups.is_empty() {
        return Err(invalid);
    }
    // Validate the effective message after folding. An empty original can
    // still be dropped, reworded or combined with a meaningful message.
    let invalid_message = groups.iter().any(|g| check_message(&g.message).is_err());
    if invalid_message && !initial {
        return Err(GitFailure::CommitMessage);
    }
    Ok(GitRewritePlan {
        steps,
        groups,
        resume: None,
        acknowledge: None,
        needs_message: invalid_message.then_some(true),
    })
}

use keepdeck_fsm::{stay, to, Next};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct Cursor {
    pub group: usize,
    pub member: usize,
    pub phase: Phase,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Phase {
    #[default]
    Ready,
    Applying,
    Blocked,
    Conflict,
    Edit,
    Committing,
    Finished,
}

pub(crate) enum Event {
    Start,
    Blocked,
    Applied { conflict: bool },
    Resume { abort: bool },
    Committed,
}

pub(crate) enum Effect {
    Apply,
    Commit,
    Pause,
    Restore,
    Publish,
}

impl Cursor {
    pub(crate) fn paused(&self) -> bool {
        matches!(self.phase, Phase::Edit | Phase::Conflict | Phase::Blocked)
    }

    pub(crate) fn can_continue(&self, resolved: bool) -> bool {
        resolved && matches!(self.phase, Phase::Edit | Phase::Conflict)
    }

    pub(crate) fn resume(
        self,
        plan: &mut GitRewritePlan,
        abort: bool,
        message: Option<String>,
        unchanged: bool,
        resolved: bool,
    ) -> Result<(), GitFailure> {
        if !self.paused()
            || (abort && (!unchanged || message.is_some()))
            || (!abort && !self.can_continue(resolved))
        {
            return Err(GitFailure::Stale);
        }
        let group = plan.groups.get_mut(self.group).ok_or(GitFailure::Stale)?;
        plan.needs_message = None;
        if let Some(text) = message {
            check_message(&text)?;
            group.message = text;
        } else if !abort && check_message(&group.message).is_err() {
            plan.needs_message = Some(true);
        }
        Ok(())
    }
}

pub(crate) fn update(plan: &GitRewritePlan, state: Cursor, event: Event) -> Next<Cursor, Effect> {
    let Some(group) = plan.groups.get(state.group) else {
        return stay();
    };
    let mut next = state;
    let effect = match (state.phase, event) {
        (Phase::Ready, Event::Start) => {
            next.phase = Phase::Applying;
            Effect::Apply
        }
        (Phase::Applying, Event::Blocked) => {
            next.phase = Phase::Blocked;
            Effect::Pause
        }
        (Phase::Edit | Phase::Conflict | Phase::Blocked, Event::Resume { abort: true }) => {
            next.phase = Phase::Finished;
            Effect::Restore
        }
        (Phase::Applying, Event::Applied { conflict: true }) => {
            next.phase = Phase::Conflict;
            Effect::Pause
        }
        (Phase::Conflict, Event::Resume { abort: false })
        | (Phase::Applying, Event::Applied { conflict: false }) => {
            if state.member + 1 < group.members.len() {
                next.member += 1;
                next.phase = Phase::Applying;
                Effect::Apply
            } else if plan
                .steps
                .iter()
                .any(|s| s.action == Action::Edit && group.members.first() == Some(&s.oid))
            {
                next.phase = Phase::Edit;
                Effect::Pause
            } else {
                next.phase = Phase::Committing;
                Effect::Commit
            }
        }
        (Phase::Edit, Event::Resume { abort: false }) => {
            next.phase = Phase::Committing;
            Effect::Commit
        }
        (Phase::Committing, Event::Committed) if state.group + 1 < plan.groups.len() => {
            next.group += 1;
            next.member = 0;
            next.phase = Phase::Applying;
            Effect::Apply
        }
        (Phase::Committing, Event::Committed) => {
            next.phase = Phase::Finished;
            Effect::Publish
        }
        _ => return stay(),
    };
    to(next).run(effect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;
    fn plan(items: &[(&str, Action, Option<&str>)]) -> Result<GitRewritePlan, GitFailure> {
        arrange(
            [("a", "One\n"), ("b", "Two\n"), ("c", "Three\n")].into_iter(),
            Some(
                items
                    .iter()
                    .map(|&(oid, action, message)| GitRewriteStep {
                        oid: oid.into(),
                        action,
                        message: message.map(str::to_owned),
                    })
                    .collect(),
            ),
        )
    }
    #[test]
    fn rewrite_requires_every_original_once_and_a_real_group_before_folding() {
        for items in [
            vec![("a", Drop, None), ("b", Drop, None), ("c", Drop, None)],
            vec![("a", Drop, None), ("b", Fixup, None), ("c", Pick, None)],
            vec![("a", Squash, None), ("b", Edit, None), ("c", Drop, None)],
            vec![("a", Pick, None), ("b", Edit, None)],
            vec![("a", Pick, None), ("a", Pick, None), ("c", Edit, None)],
            vec![("a", Pick, None), ("b", Pick, None), ("HEAD~1", Drop, None)],
            vec![
                ("a", Pick, None),
                ("b", Fixup, Some("no")),
                ("c", Drop, None),
            ],
        ] {
            assert!(plan(&items).is_err());
        }
        assert!(matches!(
            plan(&[
                ("a", Edit, Some("\0")),
                ("b", Pick, None),
                ("c", Pick, None)
            ]),
            Err(GitFailure::CommitMessage)
        ));
    }
    #[test]
    fn initial_empty_messages_require_a_reviewed_replacement_or_drop() {
        let originals = || [("a", ""), ("b", "Two")].into_iter();
        let draft = arrange(originals(), None).unwrap();
        assert_eq!(draft.needs_message, Some(true));
        assert_eq!(draft.groups[0].message, "");
        let mut steps = draft.steps;
        steps[0].message = Some(" ".into());
        assert!(matches!(
            arrange(originals(), Some(steps.clone())),
            Err(GitFailure::CommitMessage)
        ));
        steps[0].action = Drop;
        steps[0].message = None;
        let dropped = arrange(originals(), Some(steps)).unwrap();
        assert_eq!(dropped.needs_message, None);
        assert_eq!(dropped.groups[0].message, "Two");
    }

    #[test]
    fn a_legacy_empty_message_allows_abort_or_reword_but_not_implicit_continue() {
        let mut saved = plan(&[("a", Edit, None), ("b", Drop, None), ("c", Drop, None)]).unwrap();
        saved.groups[0].message.clear();
        let cursor = Cursor {
            phase: Phase::Edit,
            ..Cursor::default()
        };
        cursor.resume(&mut saved, false, None, true, true).unwrap();
        assert_eq!(saved.needs_message, Some(true));
        assert_eq!(
            cursor.resume(&mut saved, false, Some(" ".into()), true, true),
            Err(GitFailure::CommitMessage)
        );
        assert!(cursor.resume(&mut saved, true, None, true, false).is_ok());
        assert_eq!(saved.needs_message, None);
        cursor
            .resume(&mut saved, false, Some("Reworded".into()), true, true)
            .unwrap();
        assert_eq!(saved.groups[0].message, "Reworded");
        assert_eq!(saved.needs_message, None);
    }

    #[test]
    fn conflict_in_a_fold_resumes_without_reapplying_and_still_stops_for_edit() {
        let plan = plan(&[("a", Edit, None), ("b", Squash, None), ("c", Pick, None)]).unwrap();
        let mut cursor = Cursor::default();
        for (event, phase, member) in [
            (Event::Start, Phase::Applying, 0),
            (Event::Applied { conflict: false }, Phase::Applying, 1),
            (Event::Applied { conflict: true }, Phase::Conflict, 1),
            (Event::Resume { abort: false }, Phase::Edit, 1),
            (Event::Resume { abort: false }, Phase::Committing, 1),
            (Event::Committed, Phase::Applying, 0),
        ] {
            let next = update(&plan, cursor, event);
            cursor = next.state.unwrap();
            assert!(cursor.phase == phase);
            assert_eq!(cursor.member, member);
        }
        assert_eq!(cursor.group, 1);
        assert!(update(&plan, cursor, Event::Resume { abort: true })
            .effects
            .is_empty());
    }
    #[test]
    fn rewrite_combines_messages_in_reordered_groups_and_preserves_explicit_text() {
        let result = plan(&[("c", Edit, None), ("a", Squash, None), ("b", Fixup, None)]).unwrap();
        assert_eq!(result.groups.len(), 1);
        assert_eq!(result.groups[0].members, ["c", "a", "b"]);
        assert_eq!(result.groups[0].message, "Three\n\nOne\n");
        let text = "Edited\n\nexec echo example\n";
        let result = plan(&[
            ("a", Pick, None),
            ("b", Drop, None),
            ("c", Squash, Some(text)),
        ])
        .unwrap();
        assert_eq!(result.groups[0].members, ["a", "c"]);
        assert_eq!(result.groups[0].message, text);
    }
}
