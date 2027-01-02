//! When a creation receipt has served. It proves that KeepDeck made a
//! worktree and its branch, so it goes only once the entry on disk says that
//! both were removed. An operation that ended with either of them kept, or a
//! folder that is merely missing, proves nothing.

use super::teardown::plan::{completed, same_receipts};
use super::State;
use crate::domain::journal::{Entry, Receipt, Step, Work};

/// The receipts whose checkout and branch `entry` records as removed.
pub(super) fn spent(entry: &Entry) -> Vec<Receipt> {
    match &entry.work {
        Work::Close { removals, .. } => completed(removals, &entry.done)
            .into_iter()
            .zip(removals)
            .filter(|(done, _)| done.checkout && done.branches)
            .filter_map(|(_, removal)| {
                let owner = removal.owner.as_deref()?;
                let ticket = &owner.ticket;
                let exact = ticket.repo == removal.repo
                    && ticket.path == removal.path
                    && removal.branches.as_slice() == std::slice::from_ref(&ticket.branch);
                (exact && owner.attempt().is_some()).then(|| owner.clone())
            })
            .collect(),
        Work::Fork {
            team: Some(team),
            ticket: Some(ticket),
            ..
        } => {
            let checkout = Step::Checkout {
                path: ticket.path.clone(),
            };
            let branch = Step::Branch {
                repo: ticket.repo.clone(),
                name: ticket.branch.clone(),
            };
            let receipt = Receipt {
                op: entry.op,
                workspace: entry.workspace.clone(),
                team: team.clone(),
                ticket: ticket.clone(),
            };
            (entry.done.contains(&checkout)
                && entry.done.contains(&branch)
                && receipt.attempt().is_some())
            .then_some(receipt)
            .into_iter()
            .collect()
        }
        _ => Vec::new(),
    }
}

/// Their files are gone: drop the same receipts from memory, in one pass.
pub(super) fn forget(state: &mut State, spent: &[Receipt]) {
    if spent.is_empty() {
        return;
    }
    let mut gone = same_receipts(&state.receipts, spent).into_iter();
    state.receipts.retain(|_| gone.next() != Some(true));
}
