//! History displaced by Fetch and history exposed by branch Push.
//! None means incomplete evidence for this repository or this attempt.
use crate::domain::wire::{GitRemoteAction, GitRemotePlan};
use keepdeck_fsm::{stay, to, Next};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_LOST: usize = 16_384;
const MAX_TOTAL: usize = 65_536;
const MAX_REPOSITORIES: usize = 4096;
const MAX_ATTEMPTS: usize = 4096;

type Evidence = Option<BTreeSet<String>>;

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Publications {
    repositories: BTreeMap<String, Evidence>,
    // Older versions could mark every unknown repository incomplete.
    full: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pushes: BTreeMap<String, LegacyPush>,
    #[serde(default)]
    attempts: BTreeMap<String, Attempt>,
}

#[derive(Deserialize, Serialize)]
struct LegacyPush {
    repository: String,
    tip: String,
}

#[derive(Deserialize, Serialize)]
struct Attempt {
    repository: String,
    ids: Evidence,
}

pub(crate) enum Event<'a> {
    Displaced {
        repository: String,
        ids: Option<Vec<String>>,
    },
    Sending {
        id: &'a str,
        repository: String,
        ids: Option<Vec<String>>,
    },
    Finished {
        id: &'a str,
        applied: bool,
    },
    Expanded {
        repository: String,
        ids: Option<Vec<String>>,
    },
}

// Only direct tracking refs are covered by replay checks and by recording
// history at each local replacement. The advertised lease is not.
pub(crate) fn covered(name: &[u8], symbolic: bool) -> bool {
    !symbolic && name.starts_with(b"refs/remotes/")
}

impl Publications {
    pub(crate) fn update(mut self, event: Event<'_>) -> Next<Self, ()> {
        let changed = match event {
            Event::Displaced { repository, ids } => self.record(repository, ids),
            Event::Sending {
                id,
                repository,
                ids,
            } => self.sending(id, repository, ids),
            Event::Finished { id, applied } => self.finish_push(id, applied),
            Event::Expanded { repository, ids } => self.migrate(repository, ids),
        };
        if changed {
            to(self)
        } else {
            stay()
        }
    }

    fn room(&self, repository: &str) -> bool {
        if self.repositories.contains_key(repository) {
            return true;
        }
        let mut keys: BTreeSet<_> = self.repositories.keys().map(String::as_str).collect();
        keys.extend(self.attempts.values().map(|a| a.repository.as_str()));
        keys.extend(self.pushes.values().map(|a| a.repository.as_str()));
        keys.len() < MAX_REPOSITORIES || keys.contains(repository)
    }

    fn total(&self) -> usize {
        self.repositories
            .values()
            .chain(self.attempts.values().map(|a| &a.ids))
            .flatten()
            .map(BTreeSet::len)
            .sum()
    }

    /// Refuse the write if even a repository-local marker cannot be stored.
    fn record(&mut self, repository: String, ids: Option<Vec<String>>) -> bool {
        if !self.room(&repository) {
            return false;
        }
        let total = self.total();
        let entry = self
            .repositories
            .entry(repository)
            .or_insert_with(|| (!self.full).then(BTreeSet::new));
        if let (Some(known), Some(ids)) = (entry.as_mut(), ids) {
            let before = known.len();
            known.extend(ids);
            if known.len() <= MAX_LOST && total - before + known.len() <= MAX_TOTAL {
                return true;
            }
        }
        *entry = None;
        true
    }

    /// A competing attempt can still be rejected. Only confirmed IDs can be
    /// shared without retaining another copy until the outcome is known.
    fn sending(&mut self, id: &str, repository: String, ids: Option<Vec<String>>) -> bool {
        if !self.room(&repository)
            || self.attempts.len() >= MAX_ATTEMPTS
            || self.attempts.contains_key(id)
            || self.pushes.contains_key(id)
        {
            return false;
        }
        let known = self.repositories.get(&repository).and_then(Option::as_ref);
        let ids = ids.and_then(|ids| {
            let delta: BTreeSet<_> = ids
                .into_iter()
                .filter(|oid| !known.is_some_and(|set| set.contains(oid)))
                .collect();
            (known.map_or(0, BTreeSet::len) + delta.len() <= MAX_LOST
                && self.total() + delta.len() <= MAX_TOTAL)
                .then_some(delta)
        });
        self.attempts.insert(id.into(), Attempt { repository, ids });
        true
    }

    fn finish_push(&mut self, id: &str, applied: bool) -> bool {
        let Some(attempt) = self.attempts.remove(id) else {
            return false;
        };
        !applied || self.record(attempt.repository, attempt.ids.map(Vec::from_iter))
    }

    pub(crate) fn legacy_tips<'a>(&'a self, repository: &'a str) -> impl Iterator<Item = &'a str> {
        self.pushes
            .values()
            .filter(move |push| push.repository == repository)
            .map(|push| push.tip.as_str())
    }

    fn migrate(&mut self, repository: String, ids: Option<Vec<String>>) -> bool {
        // Another reader may already have converted this repository.
        if self.legacy_tips(&repository).next().is_none() {
            return true;
        }
        if !self.record(repository.clone(), ids) {
            return false;
        }
        self.pushes.retain(|_, push| push.repository != repository);
        true
    }

    pub(crate) fn published<'a>(
        &self,
        repository: &str,
        commits: impl Iterator<Item = &'a str> + Clone,
    ) -> bool {
        let overlaps = |ids: &Evidence| {
            ids.as_ref()
                .is_none_or(|set| commits.clone().any(|id| set.contains(id)))
        };
        self.repositories
            .get(repository)
            .map_or(self.full, overlaps)
            || self
                .attempts
                .values()
                .any(|a| a.repository == repository && overlaps(&a.ids))
    }
}

// Renaming transfers each direct ref in the same transaction. The other
// destructive actions have to preserve the history before dropping the ref.
impl GitRemotePlan {
    pub(crate) fn retired_tracking(&self) -> BTreeSet<&[u8]> {
        use GitRemoteAction::*;
        match self.action {
            Remove { .. } | SetUrl { .. } => self.refs.iter().map(|name| name.as_bytes()).collect(),
            ForgetTracking { .. } => self
                .tracking
                .iter()
                .filter_map(|t| t.before.as_ref())
                .map(|before| before.reference.as_bytes())
                .collect(),
            Rename { .. } | Add { .. } | SetUpstream { .. } | UnsetUpstream { .. } => {
                BTreeSet::new()
            }
        }
    }
}
