//! Match the journal to an ordered plan without sorting the plan itself.
//! Boot checks receipts before stopping. The final plan can also contain
//! folders discovered afterwards, so it matches the same keys again.

use super::{CloseGitFailure, Dir, Planned, Removal, Step, StepStatus};
use crate::domain::journal::Receipt;

#[derive(Clone, Copy)]
enum Key<'a> {
    Checkout(&'a Dir),
    Branch(&'a Dir, &'a str),
    Disarm(&'a Dir),
    Stores,
    Tag(&'a Dir, &'a str),
    Discard,
    Attempt(&'a str),
}

impl<'a> Key<'a> {
    fn step(step: &'a Step) -> Self {
        match step {
            Step::Checkout { path } => Self::Checkout(path),
            Step::Branch { repo, name } => Self::Branch(repo, name),
            Step::Disarm { dir } => Self::Disarm(dir),
            Step::Stores => Self::Stores,
            Step::Tag { path, name } => Self::Tag(path, name),
            Step::Discard => Self::Discard,
        }
    }

    fn failure(failure: &'a CloseGitFailure) -> Self {
        match failure {
            CloseGitFailure::Checkout { path, .. } => Self::Checkout(path),
            CloseGitFailure::Branch { repo, name, .. } => Self::Branch(repo, name),
        }
    }

    // Zero ends the key. A separator outside 1..=256 keeps the boundary
    // between repository and branch distinct even for arbitrary old data.
    fn digit(self, at: usize) -> u16 {
        let (kind, path, name) = match self {
            Self::Checkout(path) => (1, path.as_str(), ""),
            Self::Branch(repo, name) => (2, repo.as_str(), name),
            Self::Disarm(dir) => (3, dir.as_str(), ""),
            Self::Stores => (4, "", ""),
            Self::Tag(path, name) => (5, path.as_str(), name),
            Self::Discard => (6, "", ""),
            Self::Attempt(attempt) => (7, attempt, ""),
        };
        if at == 0 { return kind }
        let i = at - 1;
        if i < path.len() {
            u16::from(path.as_bytes()[i]) + 1
        } else if i == path.len() {
            257
        } else {
            name.as_bytes().get(i - path.len() - 1).map_or(0, |b| u16::from(*b) + 1)
        }
    }
}

/// Partition only on a bit that varies, so both resulting ranges are
/// nonempty. Each key participates in at most nine splits per digit.
/// Long common prefixes consume no stack space.
fn groups<T>(rows: &mut [(Key<'_>, T)], mut visit: impl FnMut(&[(Key<'_>, T)])) {
    let mut pending = vec![(rows, 0)];
    while let Some((rows, mut at)) = pending.pop() {
        let Some(&(key, _)) = rows.first() else { continue };
        loop {
            let digit = key.digit(at);
            let diff = rows.iter().fold(0, |bits, (key, _)| bits | (digit ^ key.digit(at)));
            if diff == 0 {
                if digit == 0 || rows.len() == 1 {
                    visit(rows);
                    break;
                }
                at += 1;
                continue;
            }
            let mask = 1 << diff.trailing_zeros();
            let mut mid = 0;
            for i in 0..rows.len() {
                if rows[i].0.digit(at) & mask == 0 {
                    rows.swap(i, mid);
                    mid += 1;
                }
            }
            let (left, right) = rows.split_at_mut(mid);
            pending.push((right, at));
            pending.push((left, at));
            break;
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::domain::machine) struct Completed {
    pub checkout: bool,
    pub branches: bool,
}

pub(in crate::domain::machine) fn completed(removals: &[Removal], done: &[Step]) -> Vec<Completed> {
    let mut result = vec![Completed { checkout: false, branches: true }; removals.len()];
    let mut rows = Vec::new();
    for (i, removal) in removals.iter().enumerate() {
        rows.push((Key::Checkout(&removal.path), Some(i)));
        rows.extend(removal.branches.iter().map(|name| (Key::Branch(&removal.repo, name), Some(i))));
    }
    rows.extend(done.iter().map(|step| (Key::step(step), None)));
    groups(&mut rows, |group| {
        let paid = group.iter().any(|(_, i)| i.is_none());
        for &(key, index) in group {
            let Some(i) = index else { continue };
            match key {
                Key::Checkout(_) => result[i].checkout = paid,
                Key::Branch(..) => result[i].branches &= paid,
                _ => {}
            }
        }
    });
    result
}

/// Which of `all` are the very receipts in `spent`, in time linear in both.
pub(in crate::domain::machine) fn same_receipts(all: &[Receipt], spent: &[Receipt]) -> Vec<bool> {
    let mut same = vec![false; all.len()];
    let key = |receipt| Receipt::attempt(receipt).map(Key::Attempt);
    let mut rows: Vec<_> = all.iter().enumerate().filter_map(|(i, receipt)| Some((key(receipt)?, Ok(i)))).collect();
    rows.extend(spent.iter().filter_map(|receipt| Some((key(receipt)?, Err(receipt)))));
    groups(&mut rows, |group| {
        let Some(receipt) = group.iter().find_map(|(_, row)| row.err()) else { return };
        for i in group.iter().filter_map(|(_, row)| row.ok()) {
            same[i] = &all[i] == receipt;
        }
    });
    same
}

enum Source {
    Plan(usize),
    Done,
    Refused,
}

#[derive(Clone, Copy, Default)]
struct Mark {
    done: bool,
    refused: bool,
    ambiguous: bool,
    skip: bool,
}

pub(super) fn restore(plan: &mut [Option<Planned>], done: &[Step], failures: &[CloseGitFailure]) {
    let mut marks = vec![Mark::default(); plan.len()];
    let mut rows: Vec<_> = plan.iter().enumerate().filter_map(|(i, item)| {
        Some((Key::step(&item.as_ref()?.step), Source::Plan(i)))
    }).collect();
    rows.extend(done.iter().map(|step| (Key::step(step), Source::Done)));
    rows.extend(failures.iter().map(|failure| (Key::failure(failure), Source::Refused)));
    groups(&mut rows, |group| {
        let mut mark = Mark::default();
        let mut first = usize::MAX;
        for (_, source) in group {
            match source {
                Source::Done => mark.done = true,
                Source::Refused => mark.refused = true,
                Source::Plan(i) => {
                    mark.ambiguous |= first != usize::MAX;
                    first = first.min(*i);
                }
            }
        }
        // Old reflogs could list one branch under several checkouts.
        // Keep only its first slot. No such list proves ownership.
        for (_, source) in group {
            if let Source::Plan(i) = source {
                marks[*i] = Mark { skip: *i != first, ..mark };
            }
        }
    });

    let mut checkout = Mark::default();
    for (slot, mark) in plan.iter_mut().zip(marks) {
        let Some(item) = slot else { continue };
        if matches!(item.step, Step::Checkout { .. }) {
            checkout = mark;
        }
        if mark.done || mark.skip {
            *slot = None;
            continue;
        }
        item.unverified |= mark.ambiguous;
        if matches!(item.step, Step::Branch { .. }) {
            item.unverified |= checkout.ambiguous;
            if checkout.done {
                item.status = StepStatus::Due;
            }
        }
        if mark.refused {
            item.status = StepStatus::Refused;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::journal::CloseGitReason;

    #[test]
    fn restored_steps_match_the_whole_path_kind_and_branch_in_original_order() {
        let prefix = format!("/{}", "long/".repeat(8192));
        let repo = Dir::new(&format!("{prefix}repo"));
        let other = Dir::new(&format!("{prefix}repoa"));
        let checkout = Step::Checkout { path: repo.clone() };
        let branch = |repo: &Dir, name: &str| Step::Branch { repo: repo.clone(), name: name.into() };
        let steps = [
            Step::Disarm { dir: repo.clone() }, checkout.clone(), branch(&repo, "ab"),
            branch(&repo, "abc"), branch(&repo, "a"), branch(&other, "b"),
        ];
        let mut plan: Vec<_> = steps.iter().map(|step| {
            let status = if matches!(step, Step::Branch { .. }) { StepStatus::AfterCheckout } else { StepStatus::Due };
            Some(Planned { step: step.clone(), removal: Some(0), unverified: false, status })
        }).collect();
        let refused = CloseGitFailure::Branch { repo: repo.clone(), name: "a".into(), reason: CloseGitReason::Unknown };
        restore(&mut plan, &[checkout, branch(&repo, "ab")], &[refused]);
        let remaining: Vec<_> = plan.iter().flatten().map(|item| (&item.step, &item.status)).collect();
        assert!(remaining == [
            (&steps[0], &StepStatus::Due), (&steps[3], &StepStatus::Due),
            (&steps[4], &StepStatus::Refused), (&steps[5], &StepStatus::Due),
        ]);
    }
}
