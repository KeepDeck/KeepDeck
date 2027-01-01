//! Rows in report order. Each index points to the same entry. Equal times
//! keep the ledger's original traversal order, including for floating sums.

use std::sync::Arc;

use rpds::RedBlackTreeMapSync as Map;

use super::index::Change;
use super::known::Sessions;
use super::sums::Entry;
use super::teams::Teams;
use crate::domain::bucket::Slot;
use crate::domain::ledger::Session;
use crate::domain::models;
use crate::domain::places::Identity;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Source {
    pub session: Arc<Session>,
    pub slot: Slot,
}

type Address = Arc<Source>;
/// None sorts just before every entry at the given millisecond.
type Moment = (i64, Option<Address>);
pub(super) type Ordered = Map<Moment, Arc<Entry>>;
type Quarter = Map<Address, (f64, Arc<Entry>)>;

#[derive(Clone, Debug, Default)]
pub(in crate::domain) struct Rows {
    pub(super) all: Ordered,
    workspaces: Map<Arc<Identity>, Ordered>,
    agents: Map<String, Ordered>,
    quarters: Map<(String, i64), Quarter>,
    pub(super) teams: Teams,
    pub(super) sessions: Sessions,
    /// The first source in ledger order chooses the key of a booked model.
    pub(super) models: Map<String, (Address, Option<Arc<models::Key>>)>,
}

impl Rows {
    pub(super) fn first(&self) -> Option<&Entry> {
        self.all.first().map(|(_, row)| row.as_ref())
    }

    pub(super) fn scoped(
        &self,
        workspace: Option<&Identity>,
        agent: Option<&str>,
    ) -> Option<&Ordered> {
        if let Some(workspace) = workspace {
            self.workspaces.get(workspace)
        } else if let Some(agent) = agent {
            self.agents.get(agent)
        } else {
            Some(&self.all)
        }
    }

    pub(super) fn shared(&self, identity: Identity) -> Arc<Identity> {
        match self.workspaces.get(&identity).and_then(|rows| rows.first()) {
            Some((_, entry)) => entry.workspace.clone(),
            None => Arc::new(identity),
        }
    }

    pub(super) fn quarter(
        &self,
        agent: &str,
        quarter: i64,
    ) -> impl Iterator<Item = (&Source, f64, &Entry)> {
        self.quarters
            .get(&(agent.to_owned(), quarter))
            .into_iter()
            .flat_map(|rows| rows.iter())
            .map(|(key, (first, row))| (key.as_ref(), *first, row.as_ref()))
    }

    pub(super) fn insert(&mut self, source: Address, first: f64, row: Arc<Entry>) {
        let at = (row.at, Some(source.clone()));
        let agent = &row.session.agent;
        self.teams.change(Change::Add, &row);
        self.sessions.change(Change::Add, &row);
        self.all.insert_mut(at.clone(), row.clone());
        insert(
            &mut self.workspaces,
            row.workspace.clone(),
            at.clone(),
            row.clone(),
        );
        insert(&mut self.agents, agent.clone(), at, row.clone());
        insert(
            &mut self.quarters,
            (agent.clone(), source.slot.quarter),
            source,
            (first, row),
        );
    }

    pub(super) fn remove(&mut self, source: Address, at: i64) -> Option<()> {
        let moment = (at, Some(source.clone()));
        let row = self.all.get(&moment)?;
        let agent = &row.session.agent;
        self.teams.change(Change::Remove, row);
        self.sessions.change(Change::Remove, row);
        remove(&mut self.workspaces, &row.workspace, &moment);
        remove(&mut self.agents, agent, &moment);
        remove(
            &mut self.quarters,
            &(agent.clone(), source.slot.quarter),
            &source,
        );
        self.all.remove_mut(&moment);
        Some(())
    }
}

fn insert<K: Ord + Clone, I: Ord + Clone, V: Clone>(
    groups: &mut Map<K, Map<I, V>>,
    group: K,
    key: I,
    value: V,
) {
    if let Some(rows) = groups.get_mut(&group) {
        rows.insert_mut(key, value);
    } else {
        groups.insert_mut(group, Map::default().insert(key, value));
    }
}

fn remove<K: Ord + Clone, I: Ord + Clone, V: Clone>(
    groups: &mut Map<K, Map<I, V>>,
    group: &K,
    key: &I,
) {
    let rows = groups.get_mut(group).expect("group of a booked row");
    rows.remove_mut(key);
    if rows.is_empty() {
        groups.remove_mut(group);
    }
}
