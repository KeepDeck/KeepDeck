//! Only commits lost from tracking need a separate record. Keep exact IDs
//! so later Git garbage collection cannot invalidate the evidence.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_LOST: usize = 16_384;
const MAX_TOTAL: usize = 65_536;
const MAX_REPOSITORIES: usize = 4096;

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Publications {
    repositories: BTreeMap<String, Option<BTreeSet<String>>>,
    full: bool,
}

impl Publications {
    /// Never evict evidence to admit a Fetch. If the record is incomplete,
    /// future replays in that repository need a manual decision.
    pub(crate) fn record(&mut self, repository: String, lost: Option<Vec<String>>) {
        if self.repositories.len() >= MAX_REPOSITORIES
            && !self.repositories.contains_key(&repository)
        {
            self.full = true;
            return;
        }
        let total: usize = self
            .repositories
            .values()
            .flatten()
            .map(BTreeSet::len)
            .sum();
        let entry = self
            .repositories
            .entry(repository)
            .or_insert_with(|| Some(BTreeSet::new()));
        if let (Some(known), Some(ids)) = (entry.as_mut(), lost) {
            let before = known.len();
            known.extend(ids);
            if known.len() <= MAX_LOST && total - before + known.len() <= MAX_TOTAL {
                return;
            }
        }
        *entry = None;
    }

    pub(crate) fn published(&self, repository: &str, first: &str) -> bool {
        match self.repositories.get(repository) {
            Some(Some(known)) => known.contains(first),
            Some(None) => true,
            None => self.full,
        }
    }
}
