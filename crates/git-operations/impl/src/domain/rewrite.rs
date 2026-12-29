//! The approved sequence is a complete permutation. The page never supplies
//! revision expressions, executable instructions or a pre-grouped result.
use super::wire::{
    GitFailure, GitRewriteAction as Action, GitRewriteGroup, GitRewritePlan, GitRewriteStep,
};
use std::collections::BTreeMap;

const MAX_MESSAGE: usize = 64 * 1024;
const MAX_MESSAGES: usize = 512 * 1024;

pub(crate) fn arrange<'a>(
    originals: impl Iterator<Item = (&'a str, &'a str)>,
    steps: Option<Vec<GitRewriteStep>>,
) -> Result<GitRewritePlan, GitFailure> {
    let invalid = GitFailure::OperationUnsupported;
    let originals: Vec<_> = originals.collect();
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
            if message.trim().is_empty()
                || message.contains('\0')
                || message.len() > MAX_MESSAGE
                || size > MAX_MESSAGES
            {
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
        if groups
            .last()
            .is_some_and(|group| group.message.len() > MAX_MESSAGE)
        {
            return Err(GitFailure::CommitMessage);
        }
    }
    if groups.is_empty() {
        return Err(invalid);
    }
    Ok(GitRewritePlan { steps, groups })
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
