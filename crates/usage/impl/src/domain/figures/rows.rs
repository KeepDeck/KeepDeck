//! Rows in report order. Each index points to the same entry. Equal times
//! keep the ledger's original traversal order, including for floating sums.

use std::collections::BTreeMap;
use std::sync::Arc;

use rpds::RedBlackTreeMapSync as Map;

use super::index::{Blocks, Change};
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
/// None sorts just before every entry at the given millisecond or quarter.
type Moment = (i64, Option<Address>);
pub(super) type Ordered = Blocks<Moment, Arc<Entry>>;
type Quarters = Blocks<Moment, (f64, Arc<Entry>)>;

#[derive(Clone, Debug, Default)]
pub(in crate::domain) struct Rows {
    pub(super) all: Ordered,
    workspaces: Map<Arc<Identity>, Ordered>,
    agents: Map<String, Ordered>,
    quarters: Map<String, Quarters>,
    pub(super) teams: Teams,
    pub(super) sessions: Sessions,
    /// The first source in ledger order chooses the key of a booked model.
    pub(super) models: Map<String, (Address, Option<Arc<models::Key>>)>,
}

impl Rows {
    /// Input is in (agent, session id, slot) order. Stable sorting only
    /// the leading integer preserves the tie breaker in both indexes.
    pub(super) fn build(
        &mut self,
        entries: Vec<(Address, f64, Arc<Entry>)>,
        single_workspace: bool,
    ) {
        let rows = entries.iter().map(|(_, _, row)| row.as_ref());
        self.sessions = Sessions::of(rows.clone());
        self.teams = Teams::of(rows);
        for agent in entries.chunk_by(|a, b| a.0.session.agent == b.0.session.agent) {
            let quarters = agent.iter().map(|(source, first, row)| {
                (
                    (source.slot.quarter, Some(source.clone())),
                    (*first, row.clone()),
                )
            });
            let first = &agent[0].0.session;
            let last = &agent[agent.len() - 1].0.session;
            let quarters = if Arc::ptr_eq(first, last) {
                Blocks::sorted_iter(quarters)
            } else {
                let mut quarters: Vec<_> = quarters.collect();
                quarters.sort_by_key(|((quarter, _), _)| *quarter);
                Blocks::sorted(quarters)
            };
            self.quarters.insert_mut(first.agent.clone(), quarters);
        }
        let mut ordered: Vec<_> = entries
            .into_iter()
            .map(|(source, _, row)| ((row.at, Some(source)), row))
            .collect();
        ordered.sort_by_key(|((at, _), _)| *at);
        self.all = Blocks::sorted(ordered);
        self.workspaces = grouped(&self.all, single_workspace, |row| &row.workspace);
        self.agents = grouped(&self.all, self.quarters.size() == 1, |row| {
            &row.session.agent
        });
    }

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
            .get(agent)
            .into_iter()
            .flat_map(move |rows| rows.since((quarter, None)))
            .take_while(move |((at, _), _)| *at == quarter)
            .map(|((_, source), (first, row))| {
                (
                    source.as_deref().expect("a ledger source"),
                    *first,
                    row.as_ref(),
                )
            })
    }

    pub(super) fn insert(&mut self, source: Address, first: f64, row: Arc<Entry>) {
        let at = (row.at, Some(source.clone()));
        let agent = &row.session.agent;
        self.teams.change(Change::Add, &row);
        self.sessions.change(Change::Add, &row);
        self.all.set(at.clone(), Some(row.clone()));
        insert(
            &mut self.workspaces,
            row.workspace.clone(),
            at.clone(),
            row.clone(),
        );
        insert(&mut self.agents, agent.clone(), at, row.clone());
        insert(
            &mut self.quarters,
            agent.clone(),
            (source.slot.quarter, Some(source)),
            (first, row),
        );
    }

    pub(super) fn remove(&mut self, source: Address, at: i64) -> Option<()> {
        let moment = (at, Some(source.clone()));
        let row = self.all.get(&moment)?;
        let agent = &row.session.agent;
        self.teams.change(Change::Remove, row);
        self.sessions.change(Change::Remove, row);
        remove(&mut self.workspaces, &row.workspace, moment.clone());
        remove(&mut self.agents, agent, moment.clone());
        remove(
            &mut self.quarters,
            agent,
            (source.slot.quarter, Some(source)),
        );
        self.all.set(moment, None);
        Some(())
    }
}

/// A sole agent or workspace can initially share the entire time index.
fn grouped<K: Ord + Clone>(
    all: &Ordered,
    single: bool,
    key: impl Fn(&Entry) -> &K,
) -> Map<K, Ordered> {
    if single {
        if let Some((_, row)) = all.first() {
            return Map::default().insert(key(row).clone(), all.clone());
        }
    }
    let mut groups = BTreeMap::<&K, Vec<_>>::new();
    for (moment, row) in all.iter() {
        groups
            .entry(key(row))
            .or_default()
            .push((moment.clone(), row.clone()));
    }
    groups
        .into_iter()
        .map(|(key, rows)| (key.clone(), Blocks::sorted(rows)))
        .collect()
}

fn insert<K: Ord + Clone, V: Clone>(
    groups: &mut Map<K, Blocks<Moment, V>>,
    group: K,
    key: Moment,
    value: V,
) {
    if let Some(rows) = groups.get_mut(&group) {
        rows.set(key, Some(value));
    } else {
        groups.insert_mut(group, Blocks::sorted(vec![(key, value)]));
    }
}

fn remove<K: Ord + Clone, V: Clone>(
    groups: &mut Map<K, Blocks<Moment, V>>,
    group: &K,
    key: Moment,
) {
    let rows = groups.get_mut(group).expect("group of a booked row");
    rows.set(key, None);
    if rows.size() == 0 {
        groups.remove_mut(group);
    }
}
