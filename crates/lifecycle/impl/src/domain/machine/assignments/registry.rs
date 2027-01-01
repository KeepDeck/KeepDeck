//! A deck is recoverable from a backup. Restoring it cannot recreate an
//! assignment that has since been retired. The second document holds only
//! the current seats and those of a deck that could not be shown, never a
//! history of agents or conversations.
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
    /// The page started empty in place of the deck with this seat, and no
    /// deck since has named it. Its absence there is not a removal.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unseen: bool,
}

impl Owner {
    fn same_seat(&self, other: &Self) -> bool {
        self.pane == other.pane && self.workspace == other.workspace && self.team == other.team
    }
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
                    unseen: false,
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

    fn holds(&self, uuid: &str, seat: &Owner) -> bool {
        self.0.get(uuid).is_some_and(|owner| owner.same_seat(seat))
    }

    /// The page started empty in place of a deck it could not show.
    pub(crate) fn unseen(mut self) -> Self {
        for owner in self.0.values_mut() {
            owner.unseen = true;
        }
        self
    }

    /// What stays granted once a deck of these rows is the current one:
    /// those of its `seats` that were `granted`, and the unseen ones it says
    /// nothing about. Any other absent seat is removed.
    fn after(
        &self,
        rows: &[SavedSeat],
        mut seats: Self,
        granted: impl Fn(&str, &Owner) -> bool,
    ) -> Self {
        seats.0.retain(|id, owner| granted(id, owner));
        if self.0.values().any(|owner| owner.unseen) {
            let claims = Claims::of(rows);
            let unseen = self.0.iter().filter(|(id, owner)| owner.unseen && !claims.cover(id, owner));
            seats.0.extend(unseen.map(|(id, owner)| (id.clone(), owner.clone())));
        }
        seats
    }

    fn after_save(&self, rows: &[SavedSeat], offered: &Self) -> Self {
        self.after(rows, Self::unique(rows), |id, owner| {
            self.holds(id, owner) || offered.holds(id, owner)
        })
    }

    pub(crate) fn panes(&self) -> impl Iterator<Item = PaneId> + '_ {
        self.0.values().map(|owner| owner.pane)
    }

    /// The machine started with no grants because the boot write failed.
    /// Keep surviving boot seats alongside any newly issued candidates.
    pub(crate) fn after_retry(
        &self,
        rows: &[SavedSeat],
        change: Option<MembershipWrite>,
    ) -> MembershipWrite {
        let change = change.unwrap_or_default();
        MembershipWrite {
            roster: self.after_save(rows, &change.roster),
            consumed: change.consumed,
        }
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
            let known = previous.unwrap_or_default();
            return if starts_empty(load, document) { known.unseen() } else { known };
        };
        let Some(known) = previous else {
            return Self::booted(&Self::default(), deck, facts).1;
        };
        let (rows, seats) = Self::booted(&known, deck, facts);
        known.after(&rows, seats, |id, owner| known.holds(id, owner))
    }

    /// The rows of a complete boot deck, and the seats they name clearly.
    fn booted(known: &Self, deck: &DeckFacts, facts: &StartFacts) -> (Vec<SavedSeat>, Self) {
        // Partial start facts cannot evict archived members. Fill only a
        // missing fact, never a present one that explicitly cleared its id.
        // Include those claims in the same duplicate check as live members.
        let prior = known
            .0
            .iter()
            .map(|(id, owner)| ((&owner.workspace, owner.pane), id))
            .collect::<BTreeMap<_, _>>();
        let mut rows = Vec::new();
        for workspace in &deck.workspaces {
            for pane in &workspace.panes {
                let uuid = match facts.panes.get(&pane.id) {
                    Some(row) => row.assignment_uuid.clone(),
                    None => prior.get(&(&workspace.id, pane.id)).copied().cloned(),
                };
                rows.push(SavedSeat {
                    pane: pane.id,
                    workspace: workspace.id.clone(),
                    team: pane.team.clone(),
                    uuid,
                });
            }
        }
        let mut seats = Self::unique(&rows);
        seats.0.retain(|_, owner| {
            facts
                .panes
                .get(&owner.pane)
                .is_none_or(|row| row.team == owner.team && row.workspace == owner.workspace)
        });
        (rows, seats)
    }
}

/// The page has no deck to show: it was set aside, now or by a launch that
/// saved nothing after it. An empty page then says nothing about old seats.
pub(crate) fn starts_empty(load: Load, document: bool) -> bool {
    load == Load::Quarantined || (load == Load::Loaded && !document)
}

/// The places and ids that decks have given to seats. A pane never leaves
/// its workspace, and pane numbers are unique only within one: panes made by
/// earlier builds were counted from 1 in each workspace, so the same number
/// can appear in another. Only both together name a place. The host now
/// draws pane numbers at random, so a clash is unlikely, but old rows still
/// read the same way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Claims {
    places: BTreeSet<(WorkspaceId, PaneId)>,
    uuids: BTreeSet<String>,
}

impl Claims {
    fn of(rows: &[SavedSeat]) -> Self {
        Self {
            places: rows.iter().map(|row| (row.workspace.clone(), row.pane)).collect(),
            uuids: rows.iter().filter_map(|row| row.uuid.clone()).collect(),
        }
    }

    fn cover(&self, uuid: &str, owner: &Owner) -> bool {
        self.uuids.contains(uuid) || self.places.contains(&(owner.workspace.clone(), owner.pane))
    }
}

/// What the launches without a readable registry leave of it once it can be
/// read again. It takes the steps the registry would have taken, and grants
/// nothing itself. A step treats an unseen seat differently, and only the
/// registry knows which seats are, so both outcomes are kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Limit {
    seen: Outcome,
    unseen: Outcome,
    /// Everything these decks named. Such a seat is granted only if kept.
    named: Claims,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Outcome {
    kept: Roster,
    /// What became of the seats no deck has named.
    others: Others,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Others {
    Seen,
    Unseen,
    Removed,
}

/// The earlier form was a bare roster of all that stays granted.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum StoredLimit {
    Current(Limit),
    Bare(Roster),
}

impl From<StoredLimit> for Limit {
    fn from(stored: StoredLimit) -> Self {
        match stored {
            StoredLimit::Current(limit) => limit,
            StoredLimit::Bare(kept) => {
                let only = Outcome { kept, others: Others::Removed };
                Self { seen: only.clone(), unseen: only, named: Claims::default() }
            }
        }
    }
}

impl Default for Limit {
    fn default() -> Self {
        let all = |others| Outcome { kept: Roster::default(), others };
        Self { seen: all(Others::Seen), unseen: all(Others::Unseen), named: Claims::default() }
    }
}

impl Outcome {
    fn start_empty(&mut self) {
        self.kept = std::mem::take(&mut self.kept).unseen();
        if self.others == Others::Seen {
            self.others = Others::Unseen;
        }
    }

    fn follow(&mut self, rows: &[SavedSeat], seats: Roster, named: &Claims) {
        self.kept = self.kept.after(rows, seats, |id, owner| {
            self.kept.holds(id, owner) || (self.others != Others::Removed && !named.cover(id, owner))
        });
        if self.others == Others::Seen {
            self.others = Others::Removed;
        }
    }
}

impl Limit {
    pub(crate) fn narrow(&self, known: Roster) -> Roster {
        let mut left = Roster::default();
        for (id, mut owner) in known.0 {
            let outcome = if owner.unseen { &self.unseen } else { &self.seen };
            owner.unseen = match outcome.kept.0.get(&id) {
                Some(kept) if kept.same_seat(&owner) => kept.unseen,
                _ if self.named.cover(&id, &owner) => continue,
                _ => match outcome.others {
                    Others::Seen => false,
                    Others::Unseen => true,
                    Others::Removed => continue,
                },
            };
            left.0.insert(id, owner);
        }
        left
    }

    /// The first save of a launch also tells how the launch began: empty, or
    /// with a complete deck.
    pub(crate) fn after_save(
        mut self,
        rows: &[SavedSeat],
        empty: bool,
        boot: Option<&(DeckFacts, StartFacts)>,
    ) -> Self {
        if empty {
            self.seen.start_empty();
            self.unseen.start_empty();
        }
        let saved = Roster::unique(rows);
        if let Some((deck, facts)) = boot {
            let (rows, seats) = Roster::booted(&saved, deck, facts);
            self.follow(&rows, seats);
        }
        self.follow(rows, saved);
        self
    }

    fn follow(&mut self, rows: &[SavedSeat], seats: Roster) {
        self.seen.follow(rows, seats.clone(), &self.named);
        self.unseen.follow(rows, seats, &self.named);
        let claims = Claims::of(rows);
        self.named.places.extend(claims.places);
        self.named.uuids.extend(claims.uuids);
    }
}

/// One-shot candidates of this launch. A command restored from the
/// operations journal has no authority to resurrect a retired assignment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Registration {
    pub(super) current: Option<Arc<Roster>>,
    issued: BTreeMap<OpId, BTreeSet<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
                            unseen: false,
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
        let roster = current.after_save(rows, &offered);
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
