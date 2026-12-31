//! Keep exact IDs for history displaced by Fetch and outgoing Push windows.
//! A pending Push or a longer series is represented by its Git tip.
use crate::domain::wire::{GitPushHistory, GitPushMode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_LOST: usize = 16_384;
const MAX_TOTAL: usize = 65_536;
const MAX_REPOSITORIES: usize = 4096;
const MAX_PUSH_TIPS: usize = 4096;
const MAX_CONFIRMED_TIPS: usize = 2048;

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Publications {
    repositories: BTreeMap<String, Option<BTreeSet<String>>>,
    full: bool,
    #[serde(default)]
    pushes: BTreeMap<String, Push>,
}

#[derive(Deserialize, Serialize)]
struct Push {
    repository: String,
    tip: String,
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

    pub(crate) fn sending(&mut self, id: &str, repository: String, tip: String) -> bool {
        if self.pushes.len() >= MAX_PUSH_TIPS || self.pushes.contains_key(id) {
            return false;
        }
        self.pushes.insert(id.into(), Push { repository, tip });
        true
    }

    pub(crate) fn finish_push(
        &mut self,
        id: &str,
        applied: bool,
        history: &GitPushHistory,
    ) -> bool {
        let Some(push) = self.pushes.remove(id) else {
            return false;
        };
        if !applied {
            return true;
        }
        if history.mode == GitPushMode::Normal
            && history.outgoing_total == history.outgoing.len() as u64
        {
            self.record(
                push.repository,
                Some(history.outgoing.iter().map(|c| c.oid.clone()).collect()),
            );
        } else if self.pushes.len() < MAX_CONFIRMED_TIPS {
            // A truncated window or a forced rewind can omit the tip
            // and its ancestors. Retain the tip for one ancestry check.
            self.pushes.insert(id.into(), push);
        } else {
            self.record(push.repository, None);
        }
        true
    }

    pub(crate) fn tips<'a>(&'a self, repository: &'a str) -> impl Iterator<Item = &'a str> {
        self.pushes
            .values()
            .filter(move |push| push.repository == repository)
            .map(|push| push.tip.as_str())
    }

    pub(crate) fn published(&self, repository: &str, oid: &str) -> bool {
        match self.repositories.get(repository) {
            Some(Some(known)) => known.contains(oid),
            Some(None) => true,
            None => self.full,
        }
    }
}
