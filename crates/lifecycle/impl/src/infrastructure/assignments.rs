//! Many identities looked up at once. The index is hashed, which the domain
//! refuses; who holds an identity stays the domain's rule.

use crate::domain::ids::PaneId;
use crate::domain::machine::{Claimants, State};
use std::collections::HashMap;

impl State {
    /// Check only the requested identities in one pass, including duplicate facts
    /// elsewhere in the deck. A missing or ambiguous identity has no holder.
    pub fn assignment_panes<'a>(
        &self,
        identities: impl IntoIterator<Item = &'a str>,
    ) -> HashMap<&'a str, Option<PaneId>> {
        let mut requested: HashMap<_, _> = identities
            .into_iter()
            .map(|uuid| (uuid, Claimants::default()))
            .collect();
        if let Some(facts) = self.starts.facts.as_ref().filter(|_| !requested.is_empty()) {
            for (&pane, fact) in &facts.panes {
                let Some(uuid) = fact.assignment_uuid.as_deref() else {
                    continue;
                };
                if let Some(claimants) = requested.get_mut(uuid) {
                    claimants.add(pane);
                }
            }
        }
        requested
            .into_iter()
            .map(|(uuid, claimants)| (uuid, self.assignment_holder(uuid, claimants)))
            .collect()
    }
}
