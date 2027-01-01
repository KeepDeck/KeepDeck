//! Project bindings, including closed conversations. Unlike worktree
//! deletion, detaching a folder only concerns users in this project.
use super::{Dir, PaneId, State, TeamAt, TeamId, WorkspaceId};
use crate::domain::doors::Observations;
use crate::domain::machine::migration::SessionHistory;
use crate::domain::model::SessionKey;
use crate::domain::world::ProjectFolder;
use std::collections::BTreeMap;

pub struct FolderUsageFacts<'a> {
    /// Current folded journal, including any gaps in the read. The global
    /// set of paths at boot has neither project nor conversation keys.
    pub history: Option<&'a SessionHistory>,
    /// From the agent contributions' resume.plan implementations. Omit
    /// unknown agents. Availability of an executable isn't a capability.
    pub supports_resume: &'a BTreeMap<String, bool>,
    /// Inspect just this folder against all known folders. With several
    /// selections the combined list cannot identify the tree's repository.
    pub inspection: Option<&'a Observations>,
    /// Original start or placement -> physical path, including aliases.
    pub resolved: &'a BTreeMap<Dir, Dir>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum FolderUser {
    Team {
        team: TeamId,
        path: Dir,
    },
    Pane {
        pane: PaneId,
        team: TeamId,
        path: Dir,
        conversation: Option<SessionKey>,
    },
    /// A journal row has no stable team id. Never infer one from a name.
    Session {
        conversation: SessionKey,
        path: Dir,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum FolderUsage {
    Missing,
    Free,
    InUse { users: Vec<FolderUser> },
    Unknown { users: Vec<FolderUser> },
}

struct Locations<'a> {
    roots: Vec<&'a Dir>,
    resolved: &'a BTreeMap<Dir, Dir>,
    incomplete: bool,
}

impl<'a> Locations<'a> {
    fn new(folder: &'a ProjectFolder, facts: &FolderUsageFacts<'a>) -> Self {
        let mut places = Self { roots: vec![&folder.path], resolved: facts.resolved, incomplete: true };
        let Some(disk) = facts.inspection else { return places };
        let [row] = disk.selected.as_slice() else { return places };
        if row.path != folder.path {
            return places;
        }
        places.roots.push(&row.resolved);
        places.incomplete = folder.identity.is_some() && folder.identity != row.identity
            || folder.git_identity.is_some() && folder.git_identity != row.git
            || folder.common.as_ref().is_some_and(|common| row.git.as_ref().map(|git| &git.common) != Some(common));
        if row.git.is_some() {
            places.roots.extend(&disk.linked);
        } else {
            // For a plain selection the inspector can also report trees
            // of other known repositories whose .git file went missing.
            places.incomplete |= disk.linked.iter().any(|tree| tree.overlaps(&row.resolved));
        }
        places
    }

    fn includes(&mut self, path: &Dir) -> bool {
        if !path.as_str().starts_with('/') {
            self.incomplete = true;
            return false;
        }
        if self.roots.iter().any(|root| root.contains(path)) {
            return true;
        }
        let Some(real) = self.resolved.get(path) else {
            self.incomplete = true;
            return false;
        };
        self.roots.iter().any(|root| root.contains(real))
    }
}

/// A snapshot, not permission to detach. Repeat with current facts before
/// changing a binding. The last folder can be just as unused as any other.
/// Only a proven move can supply a different observed binding. Recorded
/// starts and tickets still name the original folder after such a move.
pub(in crate::domain::machine) fn folder_usage(
    state: &State,
    workspace: &WorkspaceId,
    folder_id: &str,
    moved: Option<&ProjectFolder>,
    facts: FolderUsageFacts<'_>,
) -> FolderUsage {
    let Some(folder) = state.world.workspaces.get(workspace).and_then(|ws| ws.folder(Some(folder_id))) else {
        return if state.boot.cleans() { FolderUsage::Missing } else { FolderUsage::Unknown { users: Vec::new() } };
    };
    let mut places = Locations::new(moved.unwrap_or(folder), &facts);
    if moved.is_some() {
        places.roots.push(&folder.path);
    }
    places.incomplete |= !state.boot.cleans() || state.facts_page != state.page;
    // Keep a known checkout even if the registration is no longer visible.
    for receipt in &state.receipts {
        if &receipt.workspace == workspace && receipt.ticket.repo == folder.path {
            places.roots.push(&receipt.ticket.path);
            if let Some(plan) = &receipt.ticket.plan {
                places.roots.push(&plan.destination);
            }
        }
    }

    let mut users = Vec::new();
    for (team, row) in &state.world.teams {
        if &row.workspace != workspace {
            continue;
        }
        let Some(path) = row.at.folder() else {
            places.incomplete = true;
            continue;
        };
        let requested = match &row.at {
            TeamAt::Creating { ticket, .. } | TeamAt::Failed { ticket } => ticket.repo == folder.path,
            TeamAt::Unplaced { .. } => {
                places.incomplete = true;
                false
            }
            TeamAt::Attached { .. } => false,
        };
        if requested || places.includes(path) {
            users.push(FolderUser::Team { team: team.clone(), path: path.clone() });
        }
    }

    let mut starts = BTreeMap::new();
    for (&pane, row) in &state.world.panes {
        if &row.workspace != workspace {
            continue;
        }
        let Some(path) = &row.start else {
            places.incomplete = true;
            continue;
        };
        let fact = state.starts.facts.as_ref().and_then(|start| start.panes.get(&pane));
        let conversation = fact
            .filter(|f| f.workspace == *workspace && f.team == row.team && f.bound && !row.remote)
            .and_then(|f| f.conversation.as_ref().filter(|key| key.agent == f.agent));
        if let Some(key) = conversation {
            places.incomplete |= starts.insert(key.clone(), path.clone()).is_some();
        }
        if places.includes(path) {
            users.push(FolderUser::Pane {
                pane,
                team: row.team.clone(),
                path: path.clone(),
                conversation: conversation.cloned(),
            });
        }
    }

    let Some(history) = facts.history else { return FolderUsage::Unknown { users } };
    places.incomplete |= history.garbage != 0
        || history.foreign != 0
        || history.ambiguous.iter().any(|session| &session.ws_id == workspace);
    for record in history.records.get(workspace).into_iter().flatten() {
        if facts.supports_resume.get(&record.agent) == Some(&false) {
            continue;
        }
        let conversation = SessionKey { agent: record.agent.clone(), session: record.session_id.clone() };
        let path = Dir::new(&record.cwd);
        places.incomplete |= conversation.agent.trim().is_empty() || conversation.session.trim().is_empty();
        if let Some(previous) = starts.insert(conversation.clone(), path.clone()) {
            if previous == path {
                continue;
            }
            // One key, two starts: retain both candidates, never choose by
            // order or by the team's current working directory.
            places.incomplete = true;
        }
        if places.includes(&path) {
            users.push(FolderUser::Session { conversation, path });
        }
    }
    if places.incomplete {
        FolderUsage::Unknown { users }
    } else if users.is_empty() {
        FolderUsage::Free
    } else {
        FolderUsage::InUse { users }
    }
}
