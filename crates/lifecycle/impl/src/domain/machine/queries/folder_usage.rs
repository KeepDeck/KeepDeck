//! Project bindings, including closed conversations. Unlike worktree
//! deletion, detaching a folder only concerns users in this project.
use super::{Dir, PaneId, State, TeamAt, TeamId, WorkspaceId};
use crate::domain::doors::{Observations, Selected};
use crate::domain::machine::migration::{RecordedStart, SessionHistory};
use crate::domain::model::SessionKey;
use crate::domain::world::{ProjectFolder, SessionOrigin};
use std::collections::{BTreeMap, BTreeSet};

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
    Session {
        conversation: SessionKey,
        path: Dir,
    },
}

impl FolderUser {
    fn recorded_start(&self) -> Option<(&SessionKey, &Dir)> {
        match self {
            Self::Pane {
                conversation: Some(key),
                path,
                ..
            }
            | Self::Session {
                conversation: key,
                path,
            } => Some((key, path)),
            Self::Team { .. }
            | Self::Pane {
                conversation: None, ..
            } => None,
        }
    }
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

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct LocationUser {
    pub workspace: WorkspaceId,
    pub team: Option<TeamId>,
    pub user: FolderUser,
}

pub(super) fn same_folder(folder: &ProjectFolder, row: &Selected) -> bool {
    folder.path == row.path && same_folder_identity(folder, row.identity.as_deref(), row.git.as_ref())
}

pub(super) fn same_folder_identity(
    folder: &ProjectFolder,
    identity: Option<&str>,
    git: Option<&crate::domain::world::GitIdentity>,
) -> bool {
    folder.identity.as_deref().is_none_or(|saved| Some(saved) == identity)
        && folder.git_identity.as_ref().is_none_or(|saved| Some(saved) == git)
        && folder
            .common
            .as_ref()
            .is_none_or(|common| git.is_some_and(|git| &git.common == common))
}

struct Locations<'a> {
    roots: Vec<&'a Dir>,
    resolved: &'a BTreeMap<Dir, Dir>,
    incomplete: bool,
}

impl<'a> Locations<'a> {
    fn new(folder: &'a ProjectFolder, facts: &FolderUsageFacts<'a>) -> Self {
        let mut places = Self {
            roots: vec![&folder.path],
            resolved: facts.resolved,
            incomplete: true,
        };
        let Some(disk) = facts.inspection else {
            return places;
        };
        let [row] = disk.selected.as_slice() else {
            return places;
        };
        if row.path != folder.path {
            return places;
        }
        places.roots.push(&row.resolved);
        places.incomplete = !same_folder(folder, row);
        if row.git.is_some() {
            places.roots.extend(&disk.linked);
        } else {
            // For a plain selection the inspector can also report trees
            // of other known repositories whose .git file went missing.
            places.incomplete |= disk.linked.iter().any(|tree| tree.overlaps(&row.resolved));
        }
        places
    }

    fn includes(&self, path: &Dir) -> Option<bool> {
        if !path.as_str().starts_with('/') {
            return None;
        }
        if self.roots.iter().any(|root| root.contains(path)) {
            return Some(true);
        }
        self.resolved
            .get(path)
            .map(|real| self.roots.iter().any(|root| root.contains(real)))
    }
}

// One start may have held both a parent and a nested checkout when the
// first one moved. Each binding keeps its own proof. Compare the original
// sets with the storing folder included, regardless of which moved first.
#[derive(Default)]
pub(super) struct Origin<'a> {
    held: BTreeSet<&'a str>,
    original: Option<BTreeSet<&'a str>>,
    conflicting: bool,
}

impl<'a> Origin<'a> {
    fn record(&mut self, id: &'a str, other_ids: Option<&'a [String]>) {
        self.held.insert(id);
        if let Some(others) = other_ids {
            let mut ids: BTreeSet<_> = others.iter().map(String::as_str).collect();
            ids.insert(id);
            self.conflicting |= self.original.as_ref().is_some_and(|known| *known != ids);
            self.original = Some(ids);
        }
        self.conflicting |= self
            .original
            .as_ref()
            .is_some_and(|ids| !self.held.is_subset(ids));
    }

    fn includes(&self, id: &str, location: Option<bool>) -> Option<bool> {
        if self.held.contains(id) {
            Some(true)
        } else if self.original.as_ref().is_some_and(|ids| !ids.contains(id)) {
            // A later attachment cannot inherit a start by reusing its path.
            Some(false)
        } else {
            location
        }
    }
}

type Origins<'a> = BTreeMap<(&'a SessionKey, &'a Dir), Origin<'a>>;

/// A snapshot, not permission to detach. Repeat with current facts before
/// changing a binding. The last folder can be just as unused as any other.
/// Only a proven move can supply a different observed binding. Recorded
/// starts and tickets still name the original folder after such a move.
pub(in crate::domain::machine) fn folder_usage(
    state: &State,
    workspace: &WorkspaceId,
    folder_id: &str,
    moved: Option<&mut ProjectFolder>,
    facts: FolderUsageFacts<'_>,
) -> FolderUsage {
    let Some(folder) = state
        .world
        .workspaces
        .get(workspace)
        .and_then(|ws| ws.folder(folder_id))
    else {
        return if state.boot.cleans() {
            FolderUsage::Missing
        } else {
            FolderUsage::Unknown { users: Vec::new() }
        };
    };
    let mut places = Locations::new(moved.as_deref().unwrap_or(folder), &facts);
    if moved.is_some() {
        places.roots.push(&folder.path);
    }
    // Keep a known checkout even if the registration is no longer visible.
    for receipt in &state.receipts {
        if &receipt.workspace == workspace && receipt.ticket.repo == folder.path {
            places.roots.push(&receipt.ticket.path);
            if let Some(plan) = &receipt.ticket.plan {
                places.roots.push(&plan.destination);
            }
        }
    }

    // A previous move can leave a different checkout at the original cwd.
    // Resolve only actual starts from this project through the saved binding.
    // The global Share check continues to compare physical paths.
    let project = &state.world.workspaces[workspace];
    let mut origins = Origins::new();
    for source in &project.folders {
        for origin in source.session_origins.iter().flatten() {
            let key = (&origin.conversation, &origin.cwd);
            origins
                .entry(key)
                .or_default()
                .record(&source.id, origin.other_folder_ids.as_deref());
        }
    }
    let used = collect_users(
        state,
        UserScope::Project {
            workspace,
            folder_id,
            origins: &origins,
        },
        &facts,
        |path, source| {
            let requested = matches!(source,
                UserSource::Team(TeamAt::Creating { ticket, .. } | TeamAt::Failed { ticket })
                    if ticket.repo == folder.path);
            if requested {
                Some(true)
            } else {
                places.includes(path)
            }
        },
    );
    let users: Vec<_> = used.users.into_iter().map(|entry| entry.user).collect();
    if places.incomplete || used.incomplete {
        return FolderUsage::Unknown { users };
    }
    if let Some(selected) = moved {
        // A pane can bind after the move. Once closed, its pane id is
        // gone from the journal, so wait for a stable conversation key.
        if users.iter().any(|user| {
            matches!(
                user,
                FolderUser::Pane {
                    conversation: None,
                    ..
                }
            )
        }) {
            return FolderUsage::Unknown { users };
        }
        let starts: BTreeSet<_> = users
            .iter()
            .filter_map(FolderUser::recorded_start)
            .collect();
        let current: BTreeSet<_> = project.folders.iter().map(|row| row.id.as_str()).collect();
        let mut remembered = Vec::new();
        for (key, cwd) in starts {
            let original = origins
                .get(&(key, cwd))
                .and_then(|row| row.original.as_ref())
                .unwrap_or(&current);
            let others = original.iter().copied().filter(|id| *id != folder_id);
            remembered.push(SessionOrigin {
                conversation: key.clone(),
                cwd: cwd.clone(),
                other_folder_ids: Some(others.map(str::to_owned).collect()),
            });
        }
        if !remembered.is_empty() || folder.session_origins.is_some() {
            selected.session_origins = Some(remembered);
        }
    }
    if users.is_empty() {
        FolderUsage::Free
    } else {
        FolderUsage::InUse { users }
    }
}

pub(super) struct CollectedUsers {
    pub users: Vec<LocationUser>,
    pub incomplete: bool,
}

impl CollectedUsers {
    fn add(
        &mut self,
        scope: UserScope<'_>,
        mut included: Option<bool>,
        entry: LocationUser,
    ) -> Option<usize> {
        if let UserScope::Project {
            folder_id, origins, ..
        } = scope
        {
            if let Some(origin) = entry
                .user
                .recorded_start()
                .and_then(|key| origins.get(&key))
            {
                self.incomplete |= origin.conflicting;
                included = origin.includes(folder_id, included);
            }
        }
        self.incomplete |=
            included.is_none() && !scope.excludes(&entry.workspace, entry.team.as_ref());
        if included != Some(true) {
            return None;
        }
        let index = self.users.len();
        self.users.push(entry);
        Some(index)
    }
}

struct SeenStart {
    path: Dir,
    team: Option<TeamId>,
    user_index: Option<usize>,
}

#[derive(Clone, Copy)]
pub(super) enum UserScope<'a> {
    Project {
        workspace: &'a WorkspaceId,
        folder_id: &'a str,
        origins: &'a Origins<'a>,
    },
    All {
        journal_confirmed: bool,
        own_team: Option<(&'a WorkspaceId, &'a TeamId)>,
    },
}

impl UserScope<'_> {
    pub fn excludes(self, workspace: &WorkspaceId, team: Option<&TeamId>) -> bool {
        matches!(self, UserScope::All { own_team: Some((own_workspace, own_team)), .. }
            if workspace == own_workspace && team == Some(own_team))
    }
}

pub(super) enum UserSource<'a> {
    Team(&'a TeamAt),
    Start,
    /// Only a journal binding, with no pane or conflicting evidence.
    HistoryOnly {
        workspace: &'a WorkspaceId,
        record: &'a RecordedStart,
    },
}

pub(super) fn collect_users(
    state: &State,
    scope: UserScope<'_>,
    facts: &FolderUsageFacts<'_>,
    mut includes: impl FnMut(&Dir, UserSource<'_>) -> Option<bool>,
) -> CollectedUsers {
    let mut used = CollectedUsers {
        users: Vec::new(),
        incomplete: !state.boot.cleans() || state.facts_page != state.page,
    };
    let in_scope = |id: &WorkspaceId| match scope {
        UserScope::Project { workspace, .. } => id == workspace,
        UserScope::All { .. } => true,
    };
    let binding = match scope {
        UserScope::Project { workspace, folder_id, .. } => state
            .starts
            .facts
            .as_ref()
            .and_then(|facts| facts.workspaces.get(workspace))
            .map(|project| (&project.teams, folder_id)),
        UserScope::All { .. } => None,
    };
    for (team, row) in &state.world.teams {
        if !in_scope(&row.workspace) {
            continue;
        }
        let Some(path) = row.at.folder() else {
            used.incomplete |= !scope.excludes(&row.workspace, Some(team));
            continue;
        };
        used.incomplete |= matches!(row.at, TeamAt::Unplaced { .. });
        // A linked checkout can survive its Git registration. The saved
        // team still names its project folder even when discovery cannot.
        let included = if binding.is_some_and(|(teams, folder_id)| {
            teams
                .get(team)
                .and_then(|at| at.source.as_ref())
                .is_some_and(|source| source.folder_id == folder_id)
        }) {
            Some(true)
        } else {
            includes(path, UserSource::Team(&row.at))
        };
        used.add(
            scope,
            included,
            LocationUser {
                workspace: row.workspace.clone(),
                team: Some(team.clone()),
                user: FolderUser::Team {
                    team: team.clone(),
                    path: path.clone(),
                },
            },
        );
    }

    let mut starts = BTreeMap::new();
    for (&pane, row) in &state.world.panes {
        if !in_scope(&row.workspace) || (row.remote && matches!(scope, UserScope::All { .. })) {
            continue;
        }
        let Some(path) = &row.start else {
            used.incomplete |= !scope.excludes(&row.workspace, Some(&row.team));
            continue;
        };
        let fact = state
            .starts
            .facts
            .as_ref()
            .and_then(|start| start.panes.get(&pane));
        let conversation = fact
            .filter(|f| {
                f.workspace == row.workspace && f.team == row.team && f.bound && !row.remote
            })
            .and_then(|f| f.conversation.as_ref().filter(|key| key.agent == f.agent));
        let user_index = used.add(
            scope,
            includes(path, UserSource::Start),
            LocationUser {
                workspace: row.workspace.clone(),
                team: Some(row.team.clone()),
                user: FolderUser::Pane {
                    pane,
                    team: row.team.clone(),
                    path: path.clone(),
                    conversation: conversation.cloned(),
                },
            },
        );
        if let Some(key) = conversation {
            let previous = starts.insert(
                (row.workspace.clone(), key.clone()),
                SeenStart {
                    path: path.clone(),
                    team: Some(row.team.clone()),
                    user_index,
                },
            );
            used.incomplete |= previous.is_some_and(|previous| {
                matches!(scope, UserScope::Project { .. })
                    || previous.user_index.is_some()
                    || user_index.is_some()
            });
        }
    }

    let Some(history) = facts.history else {
        used.incomplete = true;
        return used;
    };
    let history_incomplete = history.garbage != 0
        || history.foreign != 0
        || history
            .ambiguous
            .iter()
            .any(|session| in_scope(&session.ws_id))
        || matches!(
            scope,
            UserScope::All {
                journal_confirmed: false,
                ..
            }
        );
    used.incomplete |= history_incomplete;
    for (workspace_id, record) in history
        .records
        .iter()
        .filter(|(id, _)| in_scope(id))
        .flat_map(|(id, records)| records.iter().map(move |record| (id, record)))
    {
        if facts.supports_resume.get(&record.agent) == Some(&false) {
            continue;
        }
        let conversation = SessionKey {
            agent: record.agent.clone(),
            session: record.session_id.clone(),
        };
        let path = Dir::new(&record.cwd);
        used.incomplete |=
            conversation.agent.trim().is_empty() || conversation.session.trim().is_empty();
        let key = (workspace_id.clone(), conversation.clone());
        let share = matches!(scope, UserScope::All { .. });
        let disputes = if share {
            state
                .usage
                .disputed_starts(workspace_id, &conversation, record)
        } else {
            None
        };
        let disputed = disputes.is_some();
        let previous = starts.get(&key);
        let source = if disputed || previous.is_some() {
            UserSource::Start
        } else {
            UserSource::HistoryOnly {
                workspace: workspace_id,
                record,
            }
        };
        let included = includes(&path, source);
        // Closing the pane leaves its evidence for this binding intact.
        used.incomplete |= disputed && included != Some(false);
        for start in disputes
            .into_iter()
            .flatten()
            .filter(|start| *start != &path)
        {
            let included = includes(start, UserSource::Start);
            used.incomplete |= included != Some(false);
            let entry = LocationUser {
                workspace: workspace_id.clone(),
                team: None,
                user: FolderUser::Session {
                    conversation: conversation.clone(),
                    path: start.clone(),
                },
            };
            if let Some(index) = previous
                .filter(|seen| &seen.path == start)
                .and_then(|seen| seen.user_index)
            {
                used.users[index] = entry;
            } else {
                used.add(scope, included, entry);
            }
        }
        let owner = if disputed {
            None
        } else {
            record.team_id.as_ref()
        };
        if let Some(previous) = previous {
            if previous.path == path {
                if share && (history_incomplete || disputed || previous.team.as_ref() != owner) {
                    // A persisted panel and a historical binding can disagree after a failed append.
                    used.incomplete |= included.is_none();
                    if let Some(index) = previous.user_index {
                        used.incomplete |= previous.team.is_some()
                            && owner.is_some()
                            && previous.team.as_ref() != owner;
                        used.users[index] = LocationUser {
                            workspace: workspace_id.clone(),
                            team: None,
                            user: FolderUser::Session { conversation, path },
                        };
                    }
                }
                continue;
            }
            // One key, two starts: retain both candidates, never choose by
            // order or by the team's current working directory.
            used.incomplete |= matches!(scope, UserScope::Project { .. })
                || previous.user_index.is_some()
                || included == Some(true);
        }
        let user_index = used.add(
            scope,
            included,
            LocationUser {
                workspace: workspace_id.clone(),
                team: owner.cloned(),
                user: FolderUser::Session {
                    conversation,
                    path: path.clone(),
                },
            },
        );
        starts.insert(
            key,
            SeenStart {
                path,
                team: owner.cloned(),
                user_index,
            },
        );
    }
    used
}
