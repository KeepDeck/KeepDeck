//! A pane number is no identity: earlier builds counted panes, and gave one
//! again after a restart. Only the identity loaded
//! with its seat or issued by the host for a successful change can return.
pub(super) mod registry;

use super::{start::StartFacts, Sent, State};
use crate::domain::command::{Cmd, Outcome, Revision};
use crate::domain::ids::PaneId;
use crate::domain::world::World;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Assignments(BTreeMap<PaneId, Expected>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Expected {
    uuid: String,
    /// None only for a seat read back from disk at the boot handshake.
    revision: Option<Revision>,
}

fn valid(uuid: &str) -> bool {
    uuid.len() == 36
        && uuid.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => b.is_ascii_digit() || matches!(b, b'a'..=b'f'),
        })
}

impl Assignments {
    pub(super) fn restore(
        &mut self,
        world: &World,
        facts: &StartFacts,
        candidates: Vec<String>,
    ) -> BTreeMap<PaneId, String> {
        let mut ids = candidates.into_iter();
        let mut missing = BTreeMap::new();
        let mut counts = BTreeMap::new();
        for uuid in facts
            .panes
            .values()
            .filter_map(|row| row.assignment_uuid.as_ref())
        {
            *counts.entry(uuid).or_insert(0) += 1;
        }
        for (&pane, row) in &world.panes {
            let Some(fact) = facts.panes.get(&pane) else {
                continue;
            };
            if row.workspace != fact.workspace || row.team != fact.team {
                continue;
            }
            match &fact.assignment_uuid {
                None => {
                    if let Some(uuid) = ids.next() {
                        missing.insert(pane, uuid);
                    }
                }
                Some(uuid) if valid(uuid) && counts[uuid] == 1 => {
                    self.0.insert(
                        pane,
                        Expected {
                            uuid: uuid.clone(),
                            revision: None,
                        },
                    );
                }
                Some(_) => {}
            }
        }
        missing
    }

    pub(super) fn received(&mut self, sent: &Sent, world: &World) {
        let Some(revision) = sent.outcome.as_ref().and_then(Outcome::revision) else {
            return;
        };
        let mut remember = |pane, uuid: &String| {
            self.0.insert(
                pane,
                Expected {
                    uuid: uuid.clone(),
                    revision: Some(revision),
                },
            );
        };
        match &sent.cmd {
            Cmd::AddTeam { members, .. } => {
                for member in members {
                    if let Some(uuid) = &member.assignment_uuid {
                        remember(member.pane, uuid);
                    }
                }
            }
            Cmd::AddPane {
                pane,
                assignment_uuid: Some(uuid),
                ..
            }
            | Cmd::MovePane {
                pane,
                assignment_uuid: Some(uuid),
                ..
            }
            | Cmd::AssignSeat {
                pane,
                assignment_uuid: Some(uuid),
                ..
            } => remember(*pane, uuid),
            Cmd::IdentifyAssignments { assignments } => {
                for (&pane, uuid) in assignments {
                    // A boot migration can finish after the workspace has closed.
                    if !world.panes.contains_key(&pane) {
                        continue;
                    }
                    // A seat change can overtake a repeated migration receipt.
                    let entry = self.0.entry(pane).or_insert_with(|| Expected {
                        uuid: uuid.clone(),
                        revision: Some(revision),
                    });
                    if entry.uuid == *uuid {
                        entry.revision = Some(revision);
                    }
                }
            }
            _ => {}
        }
    }

    /// On reload a higher save can belong to a page that never saw the write.
    /// Only a new receipt can reinstate an unconfirmed assignment.
    pub(super) fn page_changed(&mut self, saved: Option<Revision>) {
        self.0.retain(|_, expected| expected.revision <= saved);
    }

    pub(super) fn remove(&mut self, pane: &PaneId) {
        self.0.remove(pane);
    }
}

impl State {
    /// Check only the requested identities in one pass, including duplicate facts
    /// elsewhere in the deck. A missing or ambiguous identity has no holder.
    pub fn assignment_panes<'a>(
        &self,
        identities: impl IntoIterator<Item = &'a str>,
    ) -> BTreeMap<&'a str, Option<PaneId>> {
        let mut requested: BTreeMap<_, _> = identities.into_iter().map(|id| (id, None)).collect();
        let Some(facts) = self.starts.facts.as_ref() else {
            return requested;
        };
        if requested.is_empty() {
            return requested;
        }
        let mut repeated = std::collections::BTreeSet::new();
        for (&pane, fact) in &facts.panes {
            let Some(uuid) = fact.assignment_uuid.as_deref() else {
                continue;
            };
            let Some((&id, slot)) = requested.get_key_value(uuid) else {
                continue;
            };
            if slot.is_some() {
                repeated.insert(id);
            }
            requested.insert(id, Some(pane));
        }
        for (&uuid, pane) in &mut requested {
            if repeated.contains(uuid)
                || pane.is_some_and(|id| self.assignment_identity(id) != Some(uuid))
            {
                *pane = None;
            }
        }
        requested
    }

    /// Identity only. Live session and resource permissions remain separate.
    pub fn assignment_uuid(&self, pane: PaneId) -> Option<&str> {
        let uuid = self.assignment_identity(pane)?;
        let facts = self.starts.facts.as_ref()?;
        (!facts
            .panes
            .iter()
            .any(|(&id, other)| id != pane && other.assignment_uuid.as_deref() == Some(uuid)))
        .then_some(uuid)
    }

    fn assignment_identity(&self, pane: PaneId) -> Option<&str> {
        if self.page != self.facts_page || self.forgotten.pane(&self.world, &pane) {
            return None;
        }
        let row = self.world.panes.get(&pane)?;
        let facts = self.starts.facts.as_ref()?;
        let fact = facts.panes.get(&pane)?;
        let expected = self.assignments.0.get(&pane)?;
        let uuid = fact.assignment_uuid.as_deref()?;
        if expected.uuid != uuid
            || self.roster().is_some_and(|roster| !roster.contains(uuid, pane, &row.workspace, &row.team))
            || !valid(uuid)
            || row.workspace != fact.workspace
            || row.team != fact.team
            || expected
                .revision
                .is_some_and(|rev| self.saved < Some(rev) || facts.deck_rev < rev)
        {
            return None;
        }
        Some(uuid)
    }
}
