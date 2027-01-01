//! A directory is usable while both the deck and the lifecycle own the
//! same attachment. Number it here, before a watch can skip a revocation.

use super::snapshot::{PanePhase, Reading, TeamPhase, WorkspacePhase};
use super::start::{placed_in, StartFacts, StartWorkspace};
use super::{project, Kind, State};
use crate::domain::dir::Dir;
use crate::domain::ids::{Counter, WorkspaceId};
use crate::domain::world::{ProjectFolder, TeamAt};
use keepdeck_lifecycle_api::{LiveDirectory, LiveGitFolder, LiveRoots, LiveWorkspace, PluginRoots, PluginWorkspace};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Assignments {
    live: LiveRoots,
    #[serde(default)]
    plugins: PluginRoots,
    next: Counter,
}

impl State {
    /// For links to local services. This says where a workspace and its
    /// teams are, independently of any caller's permission to use them.
    pub fn live_roots(&self) -> &LiveRoots {
        &self.roots.live
    }

    pub fn plugin_roots(&self) -> &PluginRoots {
        &self.roots.plugins
    }
}

fn matches_directory(cwd: &str, known: &Dir) -> bool {
    // Dir removes surrounding whitespace. Never grant a neighbouring
    // folder because its name happens to end in a space.
    cwd.starts_with('/') && known.as_str().starts_with('/') && !cwd.contains('\0')
        && cwd.trim_end_matches('/') == known.as_str().trim_end_matches('/')
}

#[test]
fn an_empty_directory_never_confirms_the_filesystem_root() {
    assert!(!matches_directory("/", &Dir::new("   ")));
    assert!(matches_directory("/", &Dir::new("/")));
}

fn directory(cwd: &str, assigned_at: u64, next: &mut Counter) -> LiveDirectory {
    let (generation, following) = next.next();
    *next = following;
    LiveDirectory { cwd: cwd.to_owned(), assigned_at, generation }
}

fn current_facts(state: &State) -> Option<&StartFacts> {
    state.starts.facts.as_ref().filter(|_| state.page == state.facts_page && state.open() && !state.sessions_down)
}

// Creation reserves a place in World before the deck has saved it.
// Neither that reservation nor a page-only move confirms a binding.
fn confirmed(read: &Reading, id: &WorkspaceId, facts: &StartFacts, fact: &StartWorkspace) -> bool {
    let Some(ws) = read.state.world.workspaces.get(id) else { return false };
    !fact.instance.is_empty()
        && fact.folder_assigned_at.unwrap_or(fact.assigned_at) <= fact.assigned_at
        && fact.assigned_at <= facts.deck_rev
        && fact.folder_id.as_deref().unwrap_or(ProjectFolder::LEGACY_ID) == ws.primary.id
        && matches_directory(&fact.cwd, &ws.primary.path) && !read.folder_leaving(&ws.primary.path)
        && !read.state.ops.values().any(|op| &op.workspace == id && matches!(op.kind, Kind::CreateWorkspace))
}

/// Detach still needs to check the original binding after withdrawing access.
pub(super) fn live_binding(state: &State, id: &WorkspaceId, instance: &str) -> bool {
    let Some(facts) = current_facts(state) else { return false };
    let read = Reading::live(state);
    read.workspace_phase(id) == Some(WorkspacePhase::Live) && facts.workspaces.get(id).is_some_and(|fact| {
        fact.archived != Some(true) && fact.instance == instance && confirmed(&read, id, facts, fact)
    })
}

fn git_folders(read: &Reading, id: &WorkspaceId, workspace: &mut Arc<LiveWorkspace>, next: &mut Counter) {
    let state = read.state;
    let project = &state.world.workspaces[id];
    // World reserves an addition before Saved. A folder edit may also
    // reserve a second copy of the same ID while retiring the old one.
    let editing = project::detaching(state, id);
    let first = &project.primary;
    let legacy = !editing && first.id == ProjectFolder::LEGACY_ID
        && first.identity.is_none() && first.git_identity.is_none();
    if legacy != workspace.legacy_git_first.is_some() {
        Arc::make_mut(workspace).legacy_git_first = legacy.then(|| {
            let (generation, following) = next.next();
            *next = following;
            generation
        });
    }
    let adding = state.ops.values().any(|op| &op.workspace == id && matches!(op.kind, Kind::AddFolder));
    let live = |folder: &ProjectFolder| {
        !(editing || adding && project.additional.last() == Some(folder))
            && folder.identity.is_some()
            && folder.git_identity.as_ref().is_some_and(|git| {
                git.identity.is_some() && folder.common.as_ref() == Some(&git.common)
            })
            && !read.folder_leaving(&folder.path)
    };
    let mut count = 0;
    for folder in project.folders().filter(|folder| live(folder)) {
        let identity = folder.identity.as_ref().expect("verified directory");
        let git = folder.git_identity.as_ref().expect("verified checkout");
        let common_identity = git.identity.as_ref().expect("verified repository");
        count += 1;
        if workspace.git_folders.get(&folder.id).is_some_and(|old| {
            old.directory.cwd == folder.path.as_str() && old.identity == *identity
                && old.root == git.root.as_str() && old.common == git.common.as_str()
                && old.common_identity == *common_identity
        }) {
            continue;
        }
        let directory = directory(folder.path.as_str(), workspace.directory.assigned_at, next);
        Arc::make_mut(workspace).git_folders.insert(folder.id.clone(), LiveGitFolder {
            directory, identity: identity.clone(), root: git.root.as_str().into(),
            common: git.common.as_str().into(), common_identity: common_identity.clone(),
        });
    }
    if workspace.git_folders.len() != count {
        Arc::make_mut(workspace).git_folders.retain(|id, _| project.folder(Some(id)).is_some_and(live));
    }
}

/// A pane keeps its directory when its team's target moves on. World and the
/// page must both place it there. A directory some team is at stays that
/// team's, even while its access is withdrawn.
fn pane_starts(read: &Reading, id: &WorkspaceId, facts: &StartFacts, workspace: &mut Arc<LiveWorkspace>, next: &mut Counter) {
    let state = read.state;
    let first = &state.world.workspaces[id].primary.path;
    let targeted = |dir: &Dir| {
        first == dir || state.world.teams.values().any(|team| team.workspace == *id && team.at.folder() == Some(dir))
    };
    let held: BTreeSet<&str> = state.world.panes.iter()
        .filter(|(_, row)| row.workspace == *id && !row.remote)
        .filter_map(|(pane, _)| {
            let fact = facts.panes.get(pane).filter(|fact| fact.instance == workspace.instance)?;
            placed_in(state, *pane, fact).filter(|dir| {
                dir.as_str().starts_with('/') && !targeted(dir) && !read.folder_leaving(dir)
                    && read.pane_phase(pane) != Some(PanePhase::Leaving)
            })
        })
        .map(Dir::as_str)
        .collect();
    if workspace.starts.keys().any(|dir| !held.contains(dir.as_str())) {
        Arc::make_mut(workspace).starts.retain(|dir, _| held.contains(dir.as_str()));
    }
    for dir in held {
        if !workspace.starts.contains_key(dir) {
            let start = directory(dir, workspace.directory.assigned_at, next);
            Arc::make_mut(workspace).starts.insert(dir.to_owned(), start);
        }
    }
}

pub(super) fn refresh(state: &mut State) {
    let mut assignments = std::mem::take(&mut state.roots);
    let Assignments { live: LiveRoots(roots), plugins: PluginRoots(plugins), next } = &mut assignments;
    if let Some(facts) = current_facts(state) {
        let read = Reading::batch(state);
        // Readers keep the old tree. Detach the outer map only for a real
        // change, and only copy the team map of a changed workspace.
        if roots.keys().any(|id| !facts.workspaces.contains_key(id)) {
            Arc::make_mut(roots).retain(|id, _| facts.workspaces.contains_key(id));
        }
        if plugins.keys().any(|id| !facts.workspaces.contains_key(id)) {
            Arc::make_mut(plugins).retain(|id, _| facts.workspaces.contains_key(id));
        }
        for (id, fact) in &facts.workspaces {
            let phase = read.workspace_phase(id);
            let folder_assigned_at = fact.folder_assigned_at.unwrap_or(fact.assigned_at);
            let confirmed = phase != Some(WorkspacePhase::Closing)
                && confirmed(&read, id, facts, fact) && !project::detaching_primary(state, id);
            let same = |instance: &str, dir: &LiveDirectory, assigned_at: u64| {
                instance == fact.instance && dir.cwd == fact.cwd && dir.assigned_at == assigned_at
            };
            // Only the plugin contract covers the archive. Keep independent
            // generations so restoring Live never revives a native writer.
            if !confirmed {
                if plugins.contains_key(id) {
                    Arc::make_mut(plugins).remove(id);
                }
            } else if !plugins.get(id).is_some_and(|old| same(&old.instance, &old.directory, folder_assigned_at.0)) {
                Arc::make_mut(plugins).insert(id.clone(), PluginWorkspace {
                    instance: fact.instance.clone(),
                    directory: directory(&fact.cwd, folder_assigned_at.0, next),
                });
            }
            if !confirmed || fact.archived == Some(true) || phase != Some(WorkspacePhase::Live) {
                if roots.contains_key(id) {
                    Arc::make_mut(roots).remove(id);
                }
                continue;
            }
            let mut workspace = roots.get(id).filter(|old| same(&old.instance, &old.directory, fact.assigned_at.0))
                .cloned().unwrap_or_else(|| Arc::new(LiveWorkspace {
                    instance: fact.instance.clone(),
                    directory: directory(&fact.cwd, fact.assigned_at.0, next),
                    teams: BTreeMap::new(),
                    git_folders: BTreeMap::new(),
                    legacy_git_first: None,
                    starts: BTreeMap::new(),
                }));
            git_folders(&read, id, &mut workspace, next);
            if workspace.teams.keys().any(|team| !fact.teams.contains_key(team)) {
                Arc::make_mut(&mut workspace).teams.retain(|team, _| fact.teams.contains_key(team));
            }
            for (team, at) in &fact.teams {
                let attached = state.world.teams.get(team).is_some_and(|row| {
                    row.workspace == *id && matches!(&row.at, TeamAt::Attached { cwd, .. }
                        if matches_directory(&at.cwd, cwd) && !read.folder_leaving(cwd))
                });
                if !attached || at.assigned_at.0 > facts.deck_rev.0 || read.team_phase(team) != Some(TeamPhase::Live)
                    || project::relinking_team(state, id, team)
                {
                    if workspace.teams.contains_key(team) {
                        Arc::make_mut(&mut workspace).teams.remove(team);
                    }
                } else if !workspace.teams.get(team).is_some_and(|old| old.cwd == at.cwd && old.assigned_at == at.assigned_at.0) {
                    Arc::make_mut(&mut workspace).teams.insert(team.clone(), directory(&at.cwd, at.assigned_at.0, next));
                }
            }
            pane_starts(&read, id, facts, &mut workspace, next);
            if !roots.get(id).is_some_and(|old| Arc::ptr_eq(old, &workspace)) {
                Arc::make_mut(roots).insert(id.clone(), workspace);
            }
        }
    } else {
        if !roots.is_empty() {
            *roots = Arc::default();
        }
        if !plugins.is_empty() {
            *plugins = Arc::default();
        }
    }
    state.roots = assignments;
}
