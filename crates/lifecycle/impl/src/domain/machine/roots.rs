//! A directory is usable while both the deck and the lifecycle own the
//! same attachment. Number it here, before a watch can skip a revocation.

use super::snapshot::{Reading, TeamPhase, WorkspacePhase};
use super::start::{StartFacts, StartWorkspace};
use super::{project, Kind, State};
use crate::domain::dir::Dir;
use crate::domain::ids::{Counter, WorkspaceId};
use crate::domain::world::{ProjectFolder, TeamAt};
use keepdeck_lifecycle_api::{LiveDirectory, LiveRoots, LiveWorkspace, PluginRoots, PluginWorkspace};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
                }));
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
