//! A deck is recoverable from a backup. Restoring it cannot recreate an
//! assignment that has since been retired. The second document holds only
//! the current seats, never a history of agents or conversations.
use super::valid;
use crate::domain::command::Cmd;
use crate::domain::ids::{OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::machine::{snapshot, start::StartFacts, Load, Op, State};
use crate::domain::world::DeckFacts;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use ts_rs::TS;

/// All panes of one serialized revision, before collapsing by pane number.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct SavedSeat {
    pub pane: PaneId,
    pub workspace: WorkspaceId,
    pub team: TeamId,
    pub uuid: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Owner {
    pane: PaneId,
    workspace: WorkspaceId,
    team: TeamId,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Roster(BTreeMap<String, Owner>);

impl Roster {
    pub(super) fn contains(
        &self,
        uuid: &str,
        pane: PaneId,
        workspace: &WorkspaceId,
        team: &TeamId,
    ) -> bool {
        self.0.get(uuid).is_some_and(|owner| {
            owner.pane == pane && &owner.workspace == workspace && &owner.team == team
        })
    }

    pub(crate) fn unique(rows: &[SavedSeat]) -> Self {
        let mut panes = BTreeSet::new();
        let mut repeated = BTreeSet::new();
        let mut owners = BTreeMap::new();
        let mut duplicates = BTreeSet::new();
        for row in rows {
            if !panes.insert(row.pane) {
                repeated.insert(row.pane);
            }
            if let Some(uuid) = row.uuid.as_deref().filter(|s| valid(s)) {
                let owner = Owner {
                    pane: row.pane,
                    workspace: row.workspace.clone(),
                    team: row.team.clone(),
                };
                if owners.insert(uuid.to_owned(), owner).is_some() {
                    duplicates.insert(uuid);
                }
            }
        }
        owners.retain(|uuid, owner| {
            !repeated.contains(&owner.pane) && !duplicates.contains(uuid.as_str())
        });
        Self(owners)
    }

    /// A deck saved without access to the authority can only narrow it.
    pub(crate) fn restricted(mut self, allowed: &Self) -> Self {
        self.0.retain(|id, owner| allowed.0.get(id) == Some(owner));
        self
    }

    /// With no readable authority, a complete boot and every saved
    /// revision must agree. An automatic empty save after a failed deck
    /// load conveys no information about existing assignments.
    pub(crate) fn retained(
        rows: &[SavedSeat],
        boot: Option<&(DeckFacts, StartFacts)>,
        loaded: bool,
        previous: Option<&Self>,
    ) -> Option<Self> {
        if !loaded && rows.is_empty() {
            return None;
        }
        let mut allowed = Self::unique(rows);
        if let Some((deck, facts)) = boot {
            allowed = Self::restore(Some(allowed), deck, Some(facts), Load::Loaded, true);
        }
        if let Some(prior) = previous {
            allowed = allowed.restricted(prior);
        }
        Some(allowed)
    }

    /// A page that started empty because its deck did not load says nothing
    /// about the seats it does not mention. Not saving them is no removal.
    fn unmentioned(&self, rows: &[SavedSeat]) -> Self {
        let ids: BTreeSet<_> = rows.iter().filter_map(|row| row.uuid.as_ref()).collect();
        let panes: BTreeSet<_> = rows.iter().map(|row| row.pane).collect();
        let mut kept = self.clone();
        kept.0
            .retain(|id, owner| !ids.contains(id) && !panes.contains(&owner.pane));
        kept
    }

    /// The machine started with no grants because the boot write failed.
    /// Keep surviving boot seats alongside any newly issued candidates.
    pub(crate) fn after_retry(
        &self,
        rows: &[SavedSeat],
        loaded: bool,
        change: Option<MembershipWrite>,
    ) -> MembershipWrite {
        let mut write = change.unwrap_or_else(|| MembershipWrite {
            roster: Self::default(),
            consumed: BTreeSet::new(),
        });
        write.roster.0.extend(Self::unique(rows).restricted(self).0);
        if !loaded {
            write.roster.0.extend(self.unmentioned(rows).0);
        }
        write
    }

    /// Only the first complete, pre-registry document is imported. A full
    /// deck includes archived workspaces. A failed read is not a deletion.
    pub fn restore(
        previous: Option<Self>,
        deck: &DeckFacts,
        facts: Option<&StartFacts>,
        load: Load,
        document: bool,
    ) -> Self {
        let Some(facts) = facts.filter(|_| document && load == Load::Loaded) else {
            return previous.unwrap_or_default();
        };
        // Partial start facts cannot evict archived members. Fill only a
        // missing fact, never a present one that explicitly cleared its id.
        // Include those claims in the same duplicate check as live members.
        let prior = previous
            .iter()
            .flat_map(|roster| &roster.0)
            .map(|(id, owner)| (owner.pane, id))
            .collect::<BTreeMap<_, _>>();
        let mut rows = Vec::new();
        for workspace in &deck.workspaces {
            for pane in &workspace.panes {
                let uuid = match facts.panes.get(&pane.id) {
                    Some(row) => row.assignment_uuid.clone(),
                    None => prior.get(&pane.id).copied().cloned(),
                };
                rows.push(SavedSeat {
                    pane: pane.id,
                    workspace: workspace.id.clone(),
                    team: pane.team.clone(),
                    uuid,
                });
            }
        }
        let mut current = Self::unique(&rows);
        current.0.retain(|uuid, owner| {
            facts
                .panes
                .get(&owner.pane)
                .is_none_or(|row| row.team == owner.team && row.workspace == owner.workspace)
                && previous
                    .as_ref()
                    .is_none_or(|known| known.0.get(uuid) == Some(owner))
        });
        current
    }
}

/// One-shot candidates of this launch. A command restored from the
/// operations journal has no authority to resurrect a retired assignment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Registration {
    pub(super) current: Option<Arc<Roster>>,
    issued: BTreeMap<OpId, BTreeSet<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MembershipWrite {
    pub roster: Roster,
    pub(crate) consumed: BTreeSet<String>,
}

impl Registration {
    pub(crate) fn issue(&mut self, op: OpId, ids: impl IntoIterator<Item = String>) {
        if self.current.is_some() {
            self.issued.insert(op, ids.into_iter().collect());
        }
    }

    pub(crate) fn retain(&mut self, ops: &BTreeMap<OpId, Op>) {
        self.issued
            .retain(|id, ids| !ids.is_empty() && ops.contains_key(id));
    }

    pub(crate) fn loaded(&mut self, roster: Option<Roster>) {
        self.current = roster.map(Arc::new);
    }

    pub(crate) fn published(&mut self, write: MembershipWrite) {
        self.current = Some(Arc::new(write.roster));
        for ids in self.issued.values_mut() {
            ids.retain(|uuid| !write.consumed.contains(uuid));
        }
    }
}

impl State {
    /// A page can save before its command receipt arrives. Only a command
    /// actually offered to this page can introduce a host-issued candidate.
    fn offers(&self) -> Roster {
        let mut offered = Roster::default();
        for (id, command) in snapshot::due_commands(self) {
            let Some(ids) = self.registration.issued.get(&id.op) else {
                continue;
            };
            let mut add = |pane, workspace: &WorkspaceId, team: &TeamId, uuid: &String| {
                if ids.contains(uuid) {
                    offered.0.insert(
                        uuid.clone(),
                        Owner {
                            pane,
                            workspace: workspace.clone(),
                            team: team.clone(),
                        },
                    );
                }
            };
            let mut at_seat = |pane: PaneId, uuid: &String| {
                if let Some(row) = self.world.panes.get(&pane) {
                    add(pane, &row.workspace, &row.team, uuid);
                }
            };
            match command {
                Cmd::AddTeam {
                    workspace,
                    team,
                    members,
                    ..
                } => {
                    for member in members {
                        if let Some(uuid) = &member.assignment_uuid {
                            add(member.pane, workspace, team, uuid);
                        }
                    }
                }
                Cmd::AddPane {
                    workspace,
                    team,
                    pane,
                    assignment_uuid: Some(uuid),
                    ..
                }
                | Cmd::MovePane {
                    workspace,
                    to: team,
                    pane,
                    assignment_uuid: Some(uuid),
                    ..
                } => {
                    add(*pane, workspace, team, uuid);
                }
                Cmd::AssignSeat {
                    pane,
                    assignment_uuid: Some(uuid),
                    ..
                } => at_seat(*pane, uuid),
                Cmd::IdentifyAssignments { assignments } => {
                    for (&pane, uuid) in assignments {
                        at_seat(pane, uuid);
                    }
                }
                _ => {}
            }
        }
        offered
    }

    pub fn roster(&self) -> Option<&Roster> {
        self.registration.current.as_deref()
    }

    pub fn prepare_memberships(&self, rows: &[SavedSeat]) -> Option<MembershipWrite> {
        let current = self.roster()?;
        let offered = self.offers();
        let mut roster = Roster::unique(rows);
        roster.0.retain(|id, owner| {
            current.0.get(id) == Some(owner) || offered.0.get(id) == Some(owner)
        });
        if !self.boot.cleans() {
            roster.0.extend(current.unmentioned(rows).0);
        }
        let seen: BTreeSet<&String> = rows.iter().filter_map(|row| row.uuid.as_ref()).collect();
        // Seeing even an ambiguous candidate consumes it. A late reply does
        // not reinstate either member of a pair after one is removed.
        let consumed = offered
            .0
            .into_keys()
            .filter(|uuid| seen.contains(uuid))
            .collect::<BTreeSet<_>>();
        (current != &roster || !consumed.is_empty()).then_some(MembershipWrite { roster, consumed })
    }
}
