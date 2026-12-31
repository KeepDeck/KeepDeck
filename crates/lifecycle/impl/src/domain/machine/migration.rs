//! Freeze the starting directory of each existing pane before a folder
//! can move. A session is addressed by project, agent and id together.
use super::{boot::Boot, start::StartFacts, State};
use crate::domain::command::Revision;
use crate::domain::ids::{AskId, PaneId, TeamId, WorkspaceId};
use crate::domain::journal::Work;
use crate::domain::world::{DeckFacts, TeamAtFacts};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct BindingFacts {
    pub sessions: BTreeMap<PaneId, String>,
    // None means the read failed, not an empty history.
    pub history: Option<SessionHistory>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct SessionHistory {
    pub records: BTreeMap<WorkspaceId, Vec<RecordedStart>>,
    pub garbage: u32,
    pub foreign: u32,
    pub ambiguous: Vec<AmbiguousSession>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct AmbiguousSession {
    pub ws_id: WorkspaceId,
    pub session_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct RecordedStart {
    pub session_id: String,
    pub agent: String,
    pub cwd: String,
    #[ts(optional)]
    pub branch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum PaneStart {
    Fixed {
        cwd: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        branch: Option<String>,
    },
    // Copy the original path and branch verbatim. Dir is only a comparison
    // key and can no longer reproduce the exact spelling from the file.
    Team,
    // The full intent stays on this pane's team until settlement.
    Pending,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct DeckMigration {
    pub revision: Revision,
    pub main: BTreeSet<TeamId>,
    pub starts: BTreeMap<PaneId, PaneStart>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Pending {
    pub ask: AskId,
    pub plan: DeckMigration,
    pub deck: DeckFacts,
    pub starts: StartFacts,
    pub candidates: Vec<String>,
}

impl BindingFacts {
    fn recorded(&self, workspace: &WorkspaceId, agent: &str, pane: PaneId) -> Result<Option<&RecordedStart>, ()> {
        let Some(id) = self.sessions.get(&pane) else { return Ok(None) };
        let history = self.history.as_ref().ok_or(())?;
        if id.is_empty() || history.garbage != 0 || history.foreign != 0
            || history.ambiguous.iter().any(|key| &key.ws_id == workspace && &key.session_id == id)
        {
            return Err(());
        }
        let mut matches = history.records.get(workspace).into_iter().flatten()
            .filter(|record| record.agent == agent && &record.session_id == id);
        let found = matches.next();
        if matches.next().is_some() || found.is_some_and(|record| record.cwd.trim().is_empty()) {
            return Err(());
        }
        Ok(found)
    }

    pub(super) fn plan(&self, state: &State, deck: &DeckFacts, starts: &StartFacts) -> Result<DeckMigration, ()> {
        let Boot::Waiting { journal } = &state.boot else { return Err(()) };
        let revision = Revision(starts.deck_rev.0.checked_add(1).ok_or(())?);
        if !state.accepts_revision(revision) {
            return Err(());
        }
        let mut plan = DeckMigration { revision, main: BTreeSet::new(), starts: BTreeMap::new() };
        for ws in &deck.workspaces {
            if ws.cwd.as_str().is_empty() {
                return Err(());
            }
            for team in &ws.teams {
                match &team.at {
                    TeamAtFacts::Attached { cwd, .. } if cwd == &ws.cwd => {
                        plan.main.insert(team.id.clone());
                    }
                    TeamAtFacts::Attached { cwd, .. } if cwd.as_str().is_empty() => return Err(()),
                    TeamAtFacts::Attached { .. } => {}
                    TeamAtFacts::Provisioning { repo, path, branch, base } => {
                        // A pending row must not inherit another ticket. A
                        // matching request still grants no permission to run Git.
                        for entry in journal {
                            let (owner, ticket) = match &entry.work {
                                Work::Create { team, ticket } | Work::Fork { team: Some(team), ticket: Some(ticket), .. } => (team, ticket),
                                _ => continue,
                            };
                            if owner == &team.id && (entry.workspace != ws.id || repo.as_ref() != Some(&ticket.repo)
                                || path != &ticket.path || branch.as_ref() != Some(&ticket.branch) || base != &ticket.base)
                            {
                                return Err(());
                            }
                        }
                    }
                }
            }
            for pane in &ws.panes {
                let fact = starts.panes.get(&pane.id).ok_or(())?;
                if fact.workspace != ws.id || fact.team != pane.team || fact.bound != self.sessions.contains_key(&pane.id) {
                    return Err(());
                }
                let team = ws.teams.iter().find(|team| team.id == pane.team).ok_or(())?;
                let start = match (self.recorded(&ws.id, &fact.agent, pane.id)?, &team.at) {
                    (Some(record), _) => PaneStart::Fixed { cwd: record.cwd.clone(), branch: record.branch.clone() },
                    (None, TeamAtFacts::Attached { .. }) => PaneStart::Team,
                    (None, TeamAtFacts::Provisioning { .. }) if !fact.bound => PaneStart::Pending,
                    _ => return Err(()),
                };
                if plan.starts.insert(pane.id, start).is_some() {
                    return Err(());
                }
            }
        }
        Ok(plan)
    }
}
