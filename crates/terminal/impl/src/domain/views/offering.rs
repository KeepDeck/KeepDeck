//! A Find that offers the view's selection, until it has its query: the
//! selection's text, or its own.
//!
//! - **Only once it is read.** A selection a word or a line of which is still
//!   read ([`super::taking`]) is waited for, and the search before goes on
//!   meanwhile. One read whole is offered; one whose word or line cannot be
//!   read, or that is gone or replaced, is not: the Find searches its own
//!   query.
//! - **Only while it is the last one.** Another Find or the search's end
//!   drops it, and so does a switch of the screens, which ends it as any
//!   search: a text that comes after that is of no use.

use keepdeck_fsm::{stay, to, Next};

use super::taking::Ended;
use super::{searches, selection, Effect, Row, ViewId, Views};
use crate::domain::search::{Findings, Search};

impl Row {
    /// Its Find that waits for the selection goes on, as that is read so far
    /// as `ended` says.
    pub(super) fn offers(&self, view: ViewId, ended: Ended) -> Option<Effect> {
        let search = self.offer.clone()?;
        Some(Effect::Offer {
            view,
            search,
            selection: self.copied().filter(|_| ended == Ended::Whole),
        })
    }

    /// What the page is told when its search is over, with a Find that had no
    /// query yet or without.
    pub(super) fn search_over(&self) -> Option<Findings> {
        let waiting = self.offer.as_ref().and_then(Search::asked);
        let waiting = waiting.map(|asked| Findings::Ended { asked });
        waiting.or_else(|| self.finding.as_ref().map(|finding| finding.ended()))
    }
}

/// The Find `search` offers `view`'s selection.
pub(super) fn offered(state: &Views, view: ViewId, search: Search) -> Next<Views, Effect> {
    let mut next = state.clone();
    let Some(row) = next.rows.get_mut(&view) else {
        return stay();
    };
    row.offer = Some(search.clone());
    let reads = row.taking.is_some();
    let next = to(next);
    if reads {
        return next;
    }
    next.run(Effect::Offer {
        view,
        search,
        selection: selection(state, view),
    })
}

/// The Find that offered `view`'s selection has its query, in `search`.
pub(super) fn came(state: &Views, view: ViewId, search: Search) -> Next<Views, Effect> {
    let waiting = state.rows.get(&view).and_then(|row| row.offer.as_ref());
    if waiting.is_none_or(|waiting| waiting.asked() != search.asked()) {
        return stay();
    }
    searches(state, view, search)
}
