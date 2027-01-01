//! The living part of the deck, as the machine keeps it: which workspaces,
//! teams and panes there are, where each team runs, who is on it. Boot builds
//! it from the deck's facts and the journal; after that only the machine's
//! operations change it, as their deck commands become durable.

use crate::domain::dir::Dir;
use crate::domain::ids::{OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::journal::Ticket;
use crate::domain::model::SessionKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

/// What the deck says, at the boot handshake.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct DeckFacts {
    pub workspaces: Vec<WorkspaceFacts>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct WorkspaceFacts {
    pub id: WorkspaceId,
    pub name: String,
    #[serde(default)]
    pub mark: Option<String>,
    /// The folders attached to the project, possibly none. Each is found by
    /// its id or its path: no place in the list means anything.
    pub folders: Vec<ProjectFolder>,
    /// Where its new worktrees go; none: a new worktree needs a place typed
    /// by hand.
    pub worktree_base: Option<Dir>,
    pub archived: bool,
    /// The deck's archive marker says an archive was under way.
    #[serde(default)]
    pub archiving: bool,
    pub teams: Vec<TeamFacts>,
    pub panes: Vec<PaneFacts>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
#[serde(rename_all = "camelCase")]
pub struct ProjectFolder {
    pub id: String,
    pub path: Dir,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub identity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub git_identity: Option<GitIdentity>,
    /// Proven during a move. A start counts only while its pane or
    /// resumable conversation still exists in this project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub session_origins: Option<Vec<SessionOrigin>>,
    /// The repository found there now — its git common dir, which every
    /// checkout of one repository shares — independent of the last verified
    /// attachment. The host fills it. None outside git.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(skip)]
    pub common: Option<Dir>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
#[serde(rename_all = "camelCase")]
pub struct SessionOrigin {
    pub conversation: SessionKey,
    pub cwd: Dir,
    // Other bindings present at the first move can still prove a claim.
    // None predates this evidence. An empty list rules out all other ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub other_folder_ids: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct GitIdentity {
    pub root: Dir,
    pub common: Dir,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub identity: Option<String>,
}

impl WorkspaceFacts {
    pub fn valid_folders(&self) -> bool {
        self.folders.iter().enumerate().all(|(i, folder)| {
            !folder.id.trim().is_empty() && !folder.path.as_str().is_empty()
                && !self.folders[..i].iter().any(|other| other.id == folder.id || other.path == folder.path)
        })
    }
}

impl ProjectFolder {
    pub fn branch_space(&self) -> &Dir {
        self.common.as_ref().unwrap_or(&self.path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct TeamFacts {
    pub id: TeamId,
    pub at: TeamAtFacts,
    /// The repository its directory is a checkout of. The host fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(skip)]
    pub common: Option<Dir>,
}

/// Where the deck says a team runs — every team runs somewhere.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum TeamAtFacts {
    Attached { cwd: Dir, branch: Option<String> },
    /// A creation the deck saved as going on; boot reconciles it with the
    /// journal.
    Provisioning { repo: Option<Dir>, path: Dir, branch: Option<String>, base: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct PaneFacts {
    /// Saved local start, including the client of a remote agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub start: Option<Dir>,
    pub id: PaneId,
    /// Every agent is on a team: the deck holds no pane without one.
    pub team: TeamId,
    /// A remote pane runs on an endpoint, in no folder of ours.
    pub remote: bool,
    pub suspended: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub name: String,
    #[serde(default)]
    pub mark: Option<String>,
    pub folders: Vec<ProjectFolder>,
    pub base: Option<Dir>,
    pub archived: bool,
}

impl Workspace {
    pub fn folder(&self, id: &str) -> Option<&ProjectFolder> {
        self.folders.iter().find(|folder| folder.id == id)
    }

    /// The folder attached at exactly this path. A checkout elsewhere is
    /// tied to its repository by evidence, never by what else is attached.
    pub fn folder_at(&self, path: &Dir) -> Option<&ProjectFolder> {
        self.folders.iter().find(|folder| folder.path == *path)
    }

    pub fn tree_base(&self, source: &ProjectFolder) -> Option<Dir> {
        self.base.clone().or_else(|| {
            source.common.as_ref()?;
            let (parent, _) = source.path.as_str().rsplit_once('/')?;
            Some(Dir::new(if parent.is_empty() { "/" } else { parent }))
        })
    }

    /// What the automatic places of `source` are named after.
    pub fn tree_name<'a>(&'a self, source: &'a ProjectFolder) -> &'a str {
        if self.folders.len() == 1 {
            return &self.name;
        }
        source.path.as_str().rsplit('/').next().unwrap_or_default()
    }
}

/// Where a team runs, as the machine knows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TeamAt {
    Attached { cwd: Dir, branch: Option<String> },
    /// Its worktree is being made by `op`'s ticket.
    Creating { op: OpId, ticket: Ticket },
    /// Its creation failed; the place stays the team's until Retry or Close.
    Failed { ticket: Ticket },
    /// A legacy request without enough information for Retry. Reserve the
    /// known place, but never let a member run there.
    Unplaced { path: Option<Dir>, branch: Option<String> },
}

impl TeamAt {
    /// The folder it holds: where it runs, or where its worktree is, or was
    /// to be, made.
    pub fn folder(&self) -> Option<&Dir> {
        match self {
            TeamAt::Attached { cwd, .. } => Some(cwd),
            TeamAt::Creating { ticket, .. } | TeamAt::Failed { ticket } => Some(&ticket.path),
            TeamAt::Unplaced { path, .. } => path.as_ref(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub workspace: WorkspaceId,
    pub at: TeamAt,
    /// The repository found at its directory. None: not known.
    #[serde(default)]
    pub common: Option<Dir>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pane {
    /// Captured at seating or when the pending checkout is confirmed.
    #[serde(default)]
    pub start: Option<Dir>,
    pub workspace: WorkspaceId,
    pub team: TeamId,
    pub remote: bool,
    pub suspended: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct World {
    pub workspaces: BTreeMap<WorkspaceId, Workspace>,
    pub teams: BTreeMap<TeamId, Team>,
    pub panes: BTreeMap<PaneId, Pane>,
}

impl World {
    pub fn folders(&self) -> impl Iterator<Item = &ProjectFolder> {
        self.workspaces.values().flat_map(|ws| &ws.folders)
    }

    /// The deck's facts as the machine's model. A team the deck saved as
    /// provisioning becomes a failed creation here — boot decides with the
    /// journal what it really is.
    pub fn from_facts(facts: &DeckFacts) -> World {
        let mut world = World::default();
        for ws in &facts.workspaces {
            world.workspaces.insert(ws.id.clone(), Workspace {
                name: ws.name.clone(), mark: ws.mark.clone(), base: ws.worktree_base.clone(), archived: ws.archived,
                folders: ws.folders.clone(),
            });
            for team in &ws.teams {
                let at = match &team.at {
                    TeamAtFacts::Attached { cwd, branch } => TeamAt::Attached { cwd: cwd.clone(), branch: branch.clone() },
                    TeamAtFacts::Provisioning { repo: Some(repo), path, branch: Some(branch), base }
                        if !repo.as_str().is_empty() && !branch.is_empty() && !path.as_str().is_empty() =>
                    {
                        TeamAt::Failed { ticket: Ticket { plan: None, birth: None, issue: None, repo: repo.clone(), path: path.clone(), branch: branch.clone(), base: base.clone() } }
                    }
                    TeamAtFacts::Provisioning { path, branch, .. } => TeamAt::Unplaced { path: Some(path.clone()), branch: branch.clone() },
                };
                world.teams.insert(team.id.clone(), Team { workspace: ws.id.clone(), at, common: team.common.clone() });
            }
            for pane in &ws.panes {
                // Older decks only carried the team placement.
                let start = pane.start.clone().or_else(|| world.team_cwd(&pane.team));
                world.panes.insert(
                    pane.id,
                    Pane { start, workspace: ws.id.clone(), team: pane.team.clone(), remote: pane.remote, suspended: pane.suspended },
                );
            }
        }
        world
    }

    /// A pending request gives no member a working directory.
    pub fn team_cwd(&self, team: &TeamId) -> Option<Dir> {
        let team = self.teams.get(team)?;
        match &team.at {
            TeamAt::Attached { cwd, .. } => Some(cwd.clone()),
            TeamAt::Creating { .. } | TeamAt::Failed { .. } | TeamAt::Unplaced { .. } => None,
        }
    }

    /// The agent's folder. A remote agent holds no claim on its local client's folder.
    pub fn pane_cwd(&self, pane: &PaneId) -> Option<Dir> {
        let pane = self.panes.get(pane)?;
        if pane.remote {
            return None;
        }
        pane.start.clone()
    }

    pub fn members(&self, team: &TeamId) -> Vec<PaneId> {
        self.panes.iter().filter(|(_, pane)| &pane.team == team).map(|(&id, _)| id).collect()
    }

    pub fn teams_of(&self, workspace: &WorkspaceId) -> Vec<TeamId> {
        self.teams.iter().filter(|(_, team)| &team.workspace == workspace).map(|(id, _)| id.clone()).collect()
    }

    pub fn panes_of(&self, workspace: &WorkspaceId) -> Vec<PaneId> {
        self.panes.iter().filter(|(_, pane)| &pane.workspace == workspace).map(|(&id, _)| id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: &str, path: &str) -> ProjectFolder {
        ProjectFolder { id: id.into(), path: Dir::new(path), identity: None, git_identity: None, session_origins: None, common: None }
    }

    pub(crate) fn facts() -> DeckFacts {
        DeckFacts {
            workspaces: vec![WorkspaceFacts {
                folders: vec![folder("app", "/repo")],
                mark: None,
                id: WorkspaceId("ws-a".into()),
                name: "app".into(),
                worktree_base: Some(Dir::new("/wt")),
                archived: false,
                archiving: false,
                teams: vec![
                    TeamFacts {
                        common: None,
                        id: TeamId("team-1".into()),
                        at: TeamAtFacts::Attached { cwd: Dir::new("/wt/kd-app-1/"), branch: Some("kd/app/1".into()) },
                    },
                    TeamFacts { common: None, id: TeamId("team-2".into()), at: TeamAtFacts::Attached { cwd: Dir::new("/repo"), branch: None } },
                    TeamFacts {
                        common: None,
                        id: TeamId("team-3".into()),
                        at: serde_json::from_str(r#"{"kind":"provisioning","path":"/wt/kd-app-3","branch":null}"#).unwrap(),
                    },
                ],
                panes: vec![
                    PaneFacts { start: None, id: PaneId(4), team: TeamId("team-1".into()), remote: false, suspended: false },
                    PaneFacts { start: None, id: PaneId(9), team: TeamId("team-2".into()), remote: false, suspended: true },
                    PaneFacts { start: None, id: PaneId(2), team: TeamId("team-1".into()), remote: true, suspended: false },
                ],
            }],
        }
    }

    #[test]
    fn a_member_runs_in_its_teams_folder() {
        let world = World::from_facts(&facts());
        assert_eq!(world.pane_cwd(&PaneId(4)), Some(Dir::new("/wt/kd-app-1")));
        assert_eq!(world.pane_cwd(&PaneId(9)), Some(Dir::new("/repo")), "a team in a project folder runs there");
        assert_eq!(world.pane_cwd(&PaneId(2)), None, "a remote pane is in no folder of ours, even on a team with one");
        assert_eq!(world.members(&TeamId("team-1".into())), [PaneId(2), PaneId(4)]);
    }

    #[test]
    fn a_creation_the_deck_saved_as_going_on_is_not_trusted_as_a_folder() {
        let world = World::from_facts(&facts());
        let team = TeamId("team-3".into());
        assert_eq!(world.team_cwd(&team), None);
        assert_eq!(world.teams[&team].at.folder(), Some(&Dir::new("/wt/kd-app-3")));
    }
}
