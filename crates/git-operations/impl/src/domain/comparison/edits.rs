use crate::domain::wire::{GitComparison, GitContent, GitFileVersion, GitLineEdit};
use imara_diff::{Algorithm, Diff, InternedInput};

pub(super) const MAX_LINES: usize = 50_000;
const MAX_EDITS: usize = 4096;

impl GitComparison {
    pub(crate) fn new(
        scope: String,
        version: String,
        before: Option<GitFileVersion>,
        after: Option<GitFileVersion>,
    ) -> Self {
        let edits = edits(before.as_ref(), after.as_ref());
        Self {
            scope,
            version,
            before,
            after,
            edits,
        }
    }
}

fn text(side: Option<&GitFileVersion>) -> Option<&str> {
    match side.map(|file| &file.content) {
        None => Some(""),
        Some(GitContent::Text { text }) => Some(text),
        Some(_) => None,
    }
}

fn edits(
    before: Option<&GitFileVersion>,
    after: Option<&GitFileVersion>,
) -> Option<Vec<GitLineEdit>> {
    // Keep CRLF and the final LF in the tokens. A trailing LF ends a line.
    let before = text(before)?.split_inclusive('\n');
    let after = text(after)?.split_inclusive('\n');
    if before.clone().chain(after.clone()).nth(MAX_LINES).is_some() {
        return None;
    }

    // Grow from actual lines. Estimating from a short prefix can reserve
    // space for a million tokens in a file with just one long final line.
    let mut input = InternedInput::default();
    input.update_before(before);
    input.update_after(after);
    // Histogram repeatedly scans the remaining suffix when edits alternate
    // with unique unchanged lines. Myers prunes unmatched tokens up front
    // and uses heuristics to bound the search for a split.
    let diff = Diff::compute(Algorithm::Myers, &input);
    let mut edits = Vec::new();
    for hunk in diff.hunks() {
        if edits.len() == MAX_EDITS {
            return None;
        }
        edits.push(GitLineEdit {
            before: hunk.before.start,
            removed: hunk.before.end - hunk.before.start,
            after: hunk.after.start,
            added: hunk.after.end - hunk.after.start,
        });
    }
    Some(edits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::wire::GitName;

    fn file(content: GitContent) -> GitFileVersion {
        GitFileVersion {
            path: GitName::Text("sample".into()),
            mode: None,
            oid: None,
            content,
        }
    }

    fn compare(before: &str, after: &str) -> Option<Vec<GitLineEdit>> {
        let side = |text: &str| file(GitContent::Text { text: text.into() });
        edits(Some(&side(before)), Some(&side(after)))
    }

    fn edit(before: u32, removed: u32, after: u32, added: u32) -> GitLineEdit {
        GitLineEdit {
            before,
            removed,
            after,
            added,
        }
    }

    #[test]
    fn ranges_follow_both_offsets_and_keep_the_exact_terminators() {
        let before = "one\r\ntwo\nthree\nfour\nfive\nsix\n";
        let after = "zero\none\r\ntwo\r\nthree\nfive\nsix";
        assert_eq!(
            compare(before, after).unwrap(),
            [
                edit(0, 0, 0, 1),
                edit(1, 1, 2, 1),
                edit(3, 1, 4, 0),
                edit(5, 1, 5, 1)
            ]
        );
        assert_eq!(compare("a\n\n", "a\n"), Some(vec![edit(1, 1, 1, 0)]));
        assert_eq!(compare("a\rb", ""), Some(vec![edit(0, 1, 0, 0)]));
        assert_eq!(compare("", "\n"), Some(vec![edit(0, 0, 0, 1)]));
    }

    #[test]
    fn non_text_is_not_an_empty_file_on_either_side() {
        for content in [
            GitContent::Binary { size: 2 },
            GitContent::TooLarge { size: 2_000_000 },
            GitContent::Symlink,
            GitContent::Gitlink,
        ] {
            let side = file(content);
            assert_eq!(edits(Some(&side), None), None);
            assert_eq!(edits(None, Some(&side)), None);
        }
    }

    #[test]
    fn the_line_budget_counts_both_sides_without_a_phantom_trailing_line() {
        let half = "\r\n".repeat(MAX_LINES / 2);
        assert_eq!(compare(&half, &half), Some(vec![]));
        assert_eq!(compare(&half, &(half.clone() + "last")), None);
    }

    #[test]
    fn alternating_changes_preserve_every_anchor_or_omit_the_entire_list() {
        let alternating = |pairs: usize| {
            let mut before = String::new();
            let mut after = String::new();
            for n in 0..pairs {
                before.push_str(&format!("old\n{n}\n"));
                after.push_str(&format!("new\n{n}\n"));
            }
            compare(&before, &after)
        };
        let edits = alternating(MAX_EDITS).unwrap();
        assert_eq!(edits.len(), MAX_EDITS);
        for (i, change) in edits.into_iter().enumerate() {
            let line = 2 * i as u32;
            assert_eq!(change, edit(line, 1, line, 1));
        }
        assert_eq!(alternating(MAX_EDITS + 1), None);
        assert_eq!(alternating(MAX_LINES / 4), None);
    }
}
