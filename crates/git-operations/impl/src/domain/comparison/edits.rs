use crate::domain::wire::{GitComparison, GitContent, GitFileVersion, GitLineEdit};
use imara_diff::{Algorithm, Diff, Interner, Token};

pub(super) const MAX_LINES: usize = 50_000;
const MAX_EDITS: usize = 4096;
// Myers has no cancellation callback. Bound each call and charge the
// search area and both frequency tables against one budget for the file.
const MAX_GAP: usize = 1024;
const MAX_AREA: usize = 1_048_576;
const POLL: usize = 512;

impl GitComparison {
    pub(crate) fn new(
        scope: String,
        version: String,
        before: Option<GitFileVersion>,
        after: Option<GitFileVersion>,
        keep_going: impl FnMut() -> bool,
    ) -> Self {
        let edits = edits(before.as_ref(), after.as_ref(), keep_going);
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
    mut keep_going: impl FnMut() -> bool,
) -> Option<Vec<GitLineEdit>> {
    // Keep CRLF and the final LF in the tokens. Never allocate from an
    // estimate based on a short prefix of a file with a long last line.
    let mut tokens = Interner::new(0);
    let mut count: usize = 0;
    let mut tokenize = |file| {
        let mut lines = Vec::new();
        for line in text(file)?.split_inclusive('\n') {
            if count == MAX_LINES || (count.is_multiple_of(POLL) && !keep_going()) {
                return None;
            }
            lines.push(tokens.intern(line));
            count += 1;
        }
        Some(lines)
    };
    let a = tokenize(before)?;
    let b = tokenize(after)?;
    let kinds = tokens.num_tokens();
    if a == b {
        return Some(Vec::new());
    }
    drop(tokens);
    let mut result = Script::new(kinds);
    let mut old = 0;
    let mut new = 0;
    let mut anchors = Vec::new();
    if a.len() + b.len() > MAX_GAP {
        anchors = ordered_matches(&a, &b, kinds as usize, &mut keep_going)?;
    }
    for (i, (x, y)) in anchors.into_iter().chain([(a.len(), b.len())]).enumerate() {
        if i % POLL == 0 && !keep_going() {
            return None;
        }
        if old < x || new < y {
            result.gap(&a[old..x], &b[new..y], old, new, &mut keep_going)?;
        }
        old = x + 1;
        new = y + 1;
    }
    Some(result.edits)
}

// Patience diff. A line appearing in a single contiguous run on each
// side contributes one pair per shared line, in order. This gives a
// run its full weight without enumerating the product of its lengths.
fn ordered_matches(
    a: &[Token],
    b: &[Token],
    kinds: usize,
    keep_going: &mut impl FnMut() -> bool,
) -> Option<Vec<(usize, usize)>> {
    const MISSING: usize = usize::MAX;
    const REPEATED: usize = usize::MAX - 1;
    let mut positions = vec![[MISSING; 2]; kinds];
    for (side, lines) in [a, b].into_iter().enumerate() {
        for (i, &token) in lines.iter().enumerate() {
            if i % POLL == 0 && !keep_going() {
                return None;
            }
            if i > 0 && lines[i - 1] == token {
                continue;
            }
            let at = &mut positions[token.0 as usize][side];
            *at = if *at == MISSING { i } else { REPEATED };
        }
    }

    // Longest increasing subsequence of matching positions on the right.
    let mut tails: Vec<(usize, usize)> = Vec::new();
    let mut previous = vec![None; a.len()];
    for (x, token) in a.iter().enumerate() {
        if x % POLL == 0 && !keep_going() {
            return None;
        }
        let [first, y] = positions[token.0 as usize];
        if first != x || y >= b.len() {
            continue;
        }
        for (offset, (left, right)) in a[x..].iter().zip(&b[y..]).enumerate() {
            if left != token || right != token {
                break;
            }
            if offset > 0 && offset % POLL == 0 && !keep_going() {
                return None;
            }
            let pair = (x + offset, y + offset);
            let n = tails.partition_point(|&(_, end)| end < pair.1);
            if n > 0 {
                previous[pair.0] = Some(tails[n - 1]);
            }
            if n == tails.len() {
                tails.push(pair);
            } else {
                tails[n] = pair;
            }
        }
    }
    let mut next = tails.last().copied();
    for entry in tails.iter_mut().rev() {
        *entry = next?;
        next = previous[entry.0];
    }
    Some(tails)
}

struct Script {
    edits: Vec<GitLineEdit>,
    budget: usize,
    kinds: u32,
    seen: Vec<bool>,
}

impl Script {
    fn new(kinds: u32) -> Self {
        Self {
            edits: Vec::new(),
            budget: MAX_AREA,
            kinds,
            seen: Vec::new(),
        }
    }

    fn push(&mut self, x: usize, removed: usize, y: usize, added: usize) -> Option<()> {
        if self.edits.len() == MAX_EDITS {
            return None;
        }
        self.edits.push(GitLineEdit {
            before: x as u32,
            removed: removed as u32,
            after: y as u32,
            added: added as u32,
        });
        Some(())
    }

    fn gap(
        &mut self,
        mut a: &[Token],
        mut b: &[Token],
        mut x: usize,
        mut y: usize,
        keep_going: &mut impl FnMut() -> bool,
    ) -> Option<()> {
        while !a.is_empty() && !b.is_empty() && a[0] == b[0] {
            a = &a[1..];
            b = &b[1..];
            x += 1;
            y += 1;
        }
        while !a.is_empty() && !b.is_empty() && a.last() == b.last() {
            a = &a[..a.len() - 1];
            b = &b[..b.len() - 1];
        }
        if a.is_empty() && b.is_empty() {
            return Some(());
        }
        if a.is_empty() || b.is_empty() || (a.len() == 1 && b.len() == 1) {
            return self.push(x, a.len(), y, b.len());
        }
        if !keep_going() {
            return None;
        }
        // One file-sized membership table, clearing only this gap's keys.
        // Disjoint gaps never need Myers, even when they are tiny.
        self.seen.resize(self.kinds as usize, false);
        for t in a {
            self.seen[t.0 as usize] = true;
        }
        let overlap = b.iter().any(|t| self.seen[t.0 as usize]);
        for t in a {
            self.seen[t.0 as usize] = false;
        }
        if !overlap {
            return self.push(x, a.len(), y, b.len());
        }
        let lines = a.len() + b.len();
        let cost = a.len() * b.len() + 2 * lines;
        if lines > MAX_GAP || cost > self.budget {
            // Generated files can repeat the same lines thousands of times,
            // with just a few substitutions and no unique anchor. Keep the
            // common lines at their exact offsets in that case.
            if a.len() == b.len() && a.iter().zip(b).filter(|(l, r)| l != r).count() <= a.len() / 16
            {
                let mut start = 0;
                for i in 0..a.len() {
                    if i % POLL == 0 && !keep_going() {
                        return None;
                    }
                    if a[i] == b[i] {
                        if i > start {
                            self.push(x + start, i - start, y + start, i - start)?;
                        }
                        start = i + 1;
                    }
                }
                // The equal suffix was trimmed above.
                return self.push(x + start, a.len() - start, y + start, b.len() - start);
            }
            // An unresolved gap invalidates the entire script.
            return None;
        }
        self.budget -= cost;
        // Myers initializes two arrays indexed by token. Dense local IDs
        // keep their total size linear in the lines across all gaps.
        let mut local = Interner::new(0);
        let mut remap = |lines: &[Token]| -> Vec<Token> {
            lines.iter().map(|t| local.intern(t.0)).collect()
        };
        let left = remap(a);
        let right = remap(b);
        let mut diff = Diff::default();
        diff.compute_with(Algorithm::Myers, &left, &right, local.num_tokens());
        for hunk in diff.hunks() {
            self.push(
                x + hunk.before.start as usize,
                hunk.before.len(),
                y + hunk.after.start as usize,
                hunk.after.len(),
            )?;
        }
        Some(())
    }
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
        edits(Some(&side(before)), Some(&side(after)), || true)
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
            assert_eq!(edits(Some(&side), None, || true), None);
            assert_eq!(edits(None, Some(&side), || true), None);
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

    #[test]
    fn thousands_of_short_gaps_do_not_pay_for_the_whole_dictionary() {
        // 12712 unique common lines followed by 4096 triples with
        // two replacements and a unique anchor on each side.
        let mut script = Script::new(12712 + 5 * MAX_EDITS as u32);
        for i in 0..MAX_EDITS {
            let line = 12712 + 3 * i;
            let old = line as u32;
            let new = 25000 + 2 * i as u32;
            script.gap(
                &[Token(old), Token(old + 1)],
                &[Token(new), Token(new + 1)],
                line,
                line,
                &mut || true,
            ).unwrap();
            assert_eq!(script.edits[i], edit(old, 2, old, 2));
        }
        assert_eq!(script.budget, MAX_AREA);
    }

    #[test]
    fn large_moves_keep_whole_runs_and_never_report_a_partial_script() {
        let run = "x\n".repeat(513);
        assert_eq!(
            compare(&format!("{run}y\n"), &format!("y\n{run}")).unwrap(),
            [edit(0, 0, 0, 1), edit(513, 1, 514, 0)]
        );
        let a = "a\n".repeat(MAX_LINES / 4);
        let b = "b\n".repeat(MAX_LINES / 4);
        let changes = compare(&format!("{a}{b}"), &format!("{b}{a}")).unwrap();
        assert_eq!(
            changes,
            [edit(0, 12500, 0, 0), edit(25000, 0, 12500, 12500)]
        );
        let left = format!("old\nanchor\n{}", "a\nb\nc\n".repeat(5000));
        let right = format!("new\nanchor\n{}", "c\nb\na\n".repeat(5000));
        assert_eq!(compare(&left, &right), None);
        assert!(compare(&a, &b).is_some());
    }

    #[test]
    fn sparse_edits_in_a_repeating_file_preserve_the_unchanged_middle() {
        let middle = "one\ntwo\n".repeat(9000);
        let before = format!("one\ntwo\n{middle}one\ntwo\n");
        let after = format!("one\nx\n{middle}y\ntwo\n");
        assert_eq!(
            compare(&before, &after).unwrap(),
            [edit(1, 1, 1, 1), edit(18002, 1, 18002, 1)]
        );
    }

    #[test]
    fn cancellation_during_matching_stops_before_emitting_the_next_gap() {
        let a = file(GitContent::Text {
            text: (0..4096).map(|i| format!("left\n{i}\n")).collect(),
        });
        let b = file(GitContent::Text {
            text: (0..4096).map(|i| format!("right\n{i}\n")).collect(),
        });
        let mut polls = 0;
        let result = edits(Some(&a), Some(&b), || {
            polls += 1;
            polls < 70
        });
        assert_eq!(polls, 70);
        assert_eq!(result, None);
    }

    #[test]
    fn mixed_permutations_preserve_every_unedited_line_on_both_sides() {
        let left: Vec<_> = (0..3000).map(|i| format!("{i}\n")).collect();
        for stride in [1, 7, 13, 89, 2999] {
            let right: Vec<_> = (0..left.len())
                .map(|i| left[i * stride % left.len()].clone())
                .collect();
            let script = compare(&left.concat(), &right.concat()).unwrap();
            let (mut x, mut y) = (0, 0);
            for change in script {
                assert_eq!(
                    left[x..change.before as usize],
                    right[y..change.after as usize]
                );
                x = (change.before + change.removed) as usize;
                y = (change.after + change.added) as usize;
            }
            assert_eq!(left[x..], right[y..]);
        }
    }
}
