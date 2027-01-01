//! A directory is usable while both the deck and the lifecycle own the
//! same attachment. Number it here, before a watch can skip a revocation.

use super::snapshot::{PanePhase, Reading, TeamPhase, WorkspacePhase};
use super::start::{placed_in, StartFacts, StartFolder, StartWorkspace};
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

pub(super) fn matches_directory(cwd: &str, known: &Dir) -> bool {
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
    read.state.world.workspaces.contains_key(id)
        && !fact.instance.is_empty()
        && fact.assigned_at <= facts.deck_rev
        && !read.state.ops.values().any(|op| &op.workspace == id && matches!(op.kind, Kind::CreateWorkspace))
}

/// The attachment both the deck and the lifecycle hold for this folder. One
/// folder losing it says nothing of the others.
fn attached<'a>(read: &Reading, id: &WorkspaceId, facts: &StartFacts, fact: &'a StartWorkspace, folder: &ProjectFolder) -> Option<&'a StartFolder> {
    fact.folders.get(&folder.id).filter(|at| {
        at.assigned_at <= facts.deck_rev
            && matches_directory(&at.cwd, &folder.path)
            && !read.folder_leaving(&folder.path)
            && !project::unsettled(read.state, id, folder)
    })
}

/// The folders attached now, each that stayed under the generation it had.
/// None: they are what `held` has already.
fn folders<'a>(
    held: &BTreeMap<String, LiveDirectory>, attached: impl Iterator<Item = (&'a str, &'a str, u64)>, next: &mut Counter,
) -> Option<BTreeMap<String, LiveDirectory>> {
    let now: BTreeMap<_, _> = attached.map(|(id, cwd, at)| {
        let kept = held.get(id).filter(|old| old.cwd == cwd && old.assigned_at == at).cloned();
        (id.to_owned(), kept.unwrap_or_else(|| directory(cwd, at, next)))
    }).collect();
    (&now != held).then_some(now)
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
    // A folder edit withdraws every repository until it is settled.
    let editing = project::detaching(state, id);
    let unproven: BTreeSet<_> = project.folders.iter()
        .filter(|folder| !editing && folder.git_identity.is_none() && workspace.folders.contains_key(&folder.id))
        .map(|folder| folder.id.clone()).collect();
    if unproven != workspace.unproven {
        Arc::make_mut(workspace).unproven = unproven;
    }
    let live = |folder: &ProjectFolder| {
        !editing && !project::unsettled(state, id, folder)
            && folder.identity.is_some()
            && folder.git_identity.as_ref().is_some_and(|git| {
                git.identity.is_some() && folder.common.as_ref() == Some(&git.common)
            })
            && !read.folder_leaving(&folder.path)
    };
    let mut count = 0;
    for folder in project.folders.iter().filter(|folder| live(folder)) {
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
        let directory = directory(folder.path.as_str(), workspace.assigned_at, next);
        Arc::make_mut(workspace).git_folders.insert(folder.id.clone(), LiveGitFolder {
            directory, identity: identity.clone(), root: git.root.as_str().into(),
            common: git.common.as_str().into(), common_identity: common_identity.clone(),
        });
    }
    if workspace.git_folders.len() != count {
        Arc::make_mut(workspace).git_folders.retain(|id, _| project.folder(id).is_some_and(live));
    }
}

/// A pane keeps its directory when its team's target moves on. World and the
/// page must both place it there. A directory some team is at stays that
/// team's, even while its access is withdrawn.
fn pane_starts(read: &Reading, id: &WorkspaceId, facts: &StartFacts, workspace: &mut Arc<LiveWorkspace>, next: &mut Counter) {
    let state = read.state;
    let targeted = |dir: &Dir| {
        state.world.workspaces[id].folder_at(dir).is_some() || state.world.teams.values().any(|team| team.workspace == *id && team.at.folder() == Some(dir))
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
            let start = directory(dir, workspace.assigned_at, next);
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
            let confirmed = phase != Some(WorkspacePhase::Closing) && confirmed(&read, id, facts, fact);
            let attached: Vec<_> = state.world.workspaces.get(id).filter(|_| confirmed).into_iter()
                .flat_map(|ws| &ws.folders)
                .filter_map(|folder| Some((folder.id.as_str(), attached(&read, id, facts, fact, folder)?)))
                .collect();
            // Only the plugin contract covers the archive. Keep independent
            // generations so restoring Live never revives a native writer.
            if !confirmed {
                if plugins.contains_key(id) {
                    Arc::make_mut(plugins).remove(id);
                }
            } else {
                let kept = plugins.get(id).filter(|old| old.instance == fact.instance);
                let none = BTreeMap::new();
                let held = kept.map_or(&none, |old| &old.folders);
                let changed = folders(held, attached.iter().map(|(id, at)| (*id, at.cwd.as_str(), at.assigned_at.0)), next);
                if kept.is_none() || changed.is_some() {
                    Arc::make_mut(plugins).insert(id.clone(), PluginWorkspace {
                        instance: fact.instance.clone(), folders: changed.unwrap_or_default(),
                    });
                }
            }
            if !confirmed || fact.archived == Some(true) || phase != Some(WorkspacePhase::Live) {
                if roots.contains_key(id) {
                    Arc::make_mut(roots).remove(id);
                }
                continue;
            }
            let mut workspace = roots.get(id)
                .filter(|old| old.instance == fact.instance && old.assigned_at == fact.assigned_at.0)
                .cloned().unwrap_or_else(|| {
                    let (generation, following) = next.next();
                    *next = following;
                    Arc::new(LiveWorkspace {
                        instance: fact.instance.clone(), assigned_at: fact.assigned_at.0, generation,
                        folders: BTreeMap::new(), teams: BTreeMap::new(), git_folders: BTreeMap::new(),
                        unproven: BTreeSet::new(), starts: BTreeMap::new(),
                    })
                });
            // A folder attached before the project was opened is live since then.
            let live = attached.iter().map(|(id, at)| (*id, at.cwd.as_str(), at.assigned_at.0.max(fact.assigned_at.0)));
            if let Some(changed) = folders(&workspace.folders, live, next) {
                Arc::make_mut(&mut workspace).folders = changed;
            }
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
