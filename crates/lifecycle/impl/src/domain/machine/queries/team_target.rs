//! A team's next start in an existing directory. The checked choice is a
//! value the caller can compare with a fresh preview before applying it.
use super::{
    folder_usage::{collect_users, same_folder, same_folder_identity, LocationUser, UserScope, UserSource},
    FolderUsageDisk, FolderUsageFacts, FolderUsageRead, FolderUser,
};
use crate::domain::{
    command::TeamSource,
    dir::Dir,
    doors::{LinkedKey, Observations, Selected, TreeSourceDisk},
    ids::{TeamId, WorkspaceId},
    machine::{capture, create, managed, roots, snapshot::Reading, State},
    model::{Refusal, SessionKey, Site, TreeSource},
    world::{GitIdentity, ProjectFolder, TeamAt, Workspace},
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum ExistingTeamTarget {
    /// The requested project folder itself.
    Main,
    Linked {
        path: Dir,
        /// The registration the person was shown. Another one at the same
        /// path is refused. Absent in requests written before it was sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        registration: Option<LinkedKey>,
    },
    /// An MCP path that must resolve to one project folder or its registered checkout.
    ProjectPath { path: Dir },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct TeamTargetRequest {
    pub workspace: WorkspaceId,
    pub instance: String,
    pub team: Option<TeamId>,
    pub folder_id: String,
    pub target: ExistingTeamTarget,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct PreviousTeamTarget {
    pub cwd: Dir,
    pub branch: Option<String>,
    #[ts(type = "number")]
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum TeamTargetHead {
    Branch { name: String },
    Detached { commit: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct TeamTargetCheckout {
    pub root: Dir,
    pub common: Dir,
    pub common_identity: Option<String>,
    pub registration: Option<LinkedKey>,
    pub head: TeamTargetHead,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct CheckedTeamTarget {
    pub request: TeamTargetRequest,
    pub previous: Option<PreviousTeamTarget>,
    pub folder: Dir,
    pub resolved_folder: Dir,
    pub folder_key: String,
    pub folder_identity: Option<String>,
    pub cwd: Dir,
    pub resolved: Dir,
    #[serde(default)]
    pub directory_key: Option<String>,
    #[serde(default)]
    pub directory_identity: Option<String>,
    /// What ties the directory to the project. A new choice always has it.
    pub source: TeamSource,
    pub git: Option<TeamTargetCheckout>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum TeamTargetPreview {
    Ready {
        checked: Box<CheckedTeamTarget>,
        users: Vec<LocationUser>,
        #[serde(rename = "requiresShare")]
        requires_share: bool,
    },
    UsageUnknown {
        users: Vec<LocationUser>,
    },
    Refused {
        refusal: Refusal,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum McpTeamSite {
    Ready { site: Site, cwd: Dir },
    UsageUnknown { users: Vec<LocationUser> },
    Refused { refusal: Refusal },
}

/// A directory an MCP caller asked for, before the disk says what it is.
pub struct McpTeamRequest {
    workspace: WorkspaceId,
    instance: String,
    at: McpPlace,
    /// The folder a new worktree is to be made from instead, if it is in Git.
    pub tree_source: Option<Dir>,
}

enum McpPlace {
    Folder(String),
    /// Whose checkout it is, only the disk can say.
    Path(Dir),
}

fn unavailable(path: &Dir) -> Refusal {
    Refusal::FolderUnavailable {
        path: path.as_str().to_owned(),
    }
}

/// The project a request is bound to, while it takes new teams.
fn bound<'a>(state: &'a State, workspace: &WorkspaceId, instance: &str) -> Result<&'a Workspace, Refusal> {
    if !state.open() {
        return Err(Refusal::BarrierUp);
    }
    let reading = Reading::live(state);
    if let Some(refusal) = capture::workspace_refusal(&reading, workspace) {
        return Err(refusal);
    }
    if !roots::live_binding(state, workspace, instance) {
        return Err(Refusal::WorkspaceChanged);
    }
    Ok(&state.world.workspaces[workspace])
}

/// Every folder, for the disk to say which of them `path` belongs to.
fn beside_every_folder(project: &Workspace, path: &Dir) -> Vec<Dir> {
    project.folders.iter().map(|folder| folder.path.clone()).chain([path.clone()]).collect()
}

impl TeamTargetRequest {
    pub fn source<'a>(&self, state: &'a State) -> Result<&'a ProjectFolder, Refusal> {
        let project = bound(state, &self.workspace, &self.instance)?;
        if let ExistingTeamTarget::ProjectPath { path } = &self.target {
            if self.team.is_some() || !path.as_str().starts_with('/') {
                return Err(Refusal::WorkspaceChanged);
            }
        }
        project.folder(&self.folder_id).ok_or(Refusal::WorkspaceChanged)
    }

    pub fn inspection_paths(&self, state: &State) -> Result<Vec<Dir>, Refusal> {
        let folder = self.source(state)?;
        Ok(match &self.target {
            ExistingTeamTarget::ProjectPath { path } => beside_every_folder(&state.world.workspaces[&self.workspace], path),
            _ => vec![folder.path.clone()],
        })
    }

    fn previous(&self, state: &State) -> Result<Option<PreviousTeamTarget>, Refusal> {
        self.team
            .as_ref()
            .map(|team| previous_target(state, &self.workspace, team))
            .transpose()
    }
}

impl McpTeamRequest {
    fn check(&self, state: &State) -> Result<(), Refusal> {
        let project = bound(state, &self.workspace, &self.instance)?;
        let there = match &self.at {
            McpPlace::Folder(id) => project.folder(id).is_some(),
            McpPlace::Path(path) => path.as_str().starts_with('/') && !project.folders.is_empty(),
        };
        there.then_some(()).ok_or(Refusal::WorkspaceChanged)
    }

    pub fn inspection_paths(&self, state: &State) -> Result<Vec<Dir>, Refusal> {
        self.check(state)?;
        let project = &state.world.workspaces[&self.workspace];
        Ok(match &self.at {
            McpPlace::Folder(id) => project.folder(id).map(|folder| folder.path.clone()).into_iter().collect(),
            McpPlace::Path(path) => beside_every_folder(project, path),
        })
    }

    fn target(self, project: &Workspace, disk: Option<&Observations>) -> Result<TeamTargetRequest, Refusal> {
        let (folder_id, target) = match self.at {
            McpPlace::Folder(id) => (id, ExistingTeamTarget::Main),
            McpPlace::Path(path) => {
                let (id, _, _) = project_path(project, &path, disk.ok_or_else(|| unavailable(&path))?)?;
                (id.to_owned(), ExistingTeamTarget::ProjectPath { path })
            }
        };
        Ok(TeamTargetRequest { workspace: self.workspace, instance: self.instance, team: None, folder_id, target })
    }

    pub fn tree_site(&self, state: &State, disk: TreeSourceDisk) -> McpTeamSite {
        let site = (|| {
            self.check(state)?;
            let McpPlace::Folder(id) = &self.at else { return Err(Refusal::WorkspaceChanged) };
            let folder = state.world.workspaces[&self.workspace].folder(id).ok_or(Refusal::WorkspaceChanged)?;
            if !same_folder_identity(folder, disk.folder_identity.as_deref(), Some(&disk.git)) {
                return Err(unavailable(&folder.path));
            }
            Ok(McpTeamSite::Ready {
                cwd: folder.path.clone(),
                site: Site::New {
                    place: None,
                    base: None,
                    source: Some(TreeSource {
                        instance: self.instance.clone(),
                        folder_id: folder.id.clone(),
                        checkout: disk.checkout,
                    }),
                },
            })
        })();
        site.unwrap_or_else(|refusal| McpTeamSite::Refused { refusal })
    }
}

/// Where the team runs now, for a choice made over it to be compared with.
pub fn previous_target(
    state: &State,
    workspace: &WorkspaceId,
    team: &TeamId,
) -> Result<PreviousTeamTarget, Refusal> {
    let row = state
        .world
        .teams
        .get(team)
        .filter(|row| &row.workspace == workspace)
        .ok_or(Refusal::NotFound)?;
    let TeamAt::Attached { cwd, branch } = &row.at else {
        return Err(Refusal::Provisioning);
    };
    let bound = state
        .live_roots()
        .0
        .get(workspace)
        .and_then(|workspace| workspace.teams.get(team))
        .ok_or(Refusal::WorkspaceChanged)?;
    Ok(PreviousTeamTarget {
        cwd: cwd.clone(),
        branch: branch.clone(),
        generation: bound.generation,
    })
}

impl CheckedTeamTarget {
    fn checkout_root(&self) -> &Dir {
        self.git.as_ref().map_or(&self.resolved, |git| &git.root)
    }

    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        let (a, b) = (self.checkout_root(), other.checkout_root());
        if self.git.is_some() && other.git.is_some() { a == b } else { a.overlaps(b) }
    }

    pub(crate) fn holds_write(&self, dir: &Dir) -> bool {
        self.checkout_root().contains(dir) || self.cwd.contains(dir)
    }

    fn overlaps_path(&self, path: &Dir) -> bool {
        // A linked checkout can be requested through an alias but start at its registered path.
        path.overlaps(self.checkout_root())
            || path.overlaps(&self.cwd)
            || matches!(&self.request.target, ExistingTeamTarget::ProjectPath { path: alias } if path.overlaps(alias))
    }

    pub fn destination(&self) -> crate::domain::command::TeamDestination {
        let branch = match self.git.as_ref().map(|git| &git.head) {
            Some(TeamTargetHead::Branch { name }) => Some(name.clone()),
            _ => None,
        };
        crate::domain::command::TeamDestination {
            cwd: self.cwd.clone(), branch, source: Some(self.source.clone()),
        }
    }
}

impl FolderUsageRead {
    /// The caller captured these folders before its first wait. Enrichment
    /// with the current Git common directory belongs to the host.
    pub fn mcp_team_request(
        &self,
        state: &State,
        folders: &[ProjectFolder],
        base: Option<&Dir>,
        directory: Option<&str>,
    ) -> Result<McpTeamRequest, Refusal> {
        let ws = state.world.workspaces.get(&self.workspace).ok_or(Refusal::WorkspaceChanged)?;
        if self.page != state.page || (directory.is_none() && ws.base.as_ref() != base) || !ws.folders.iter().map(|folder| {
            (&folder.id, &folder.path, &folder.identity, &folder.git_identity)
        }).eq(folders.iter().map(|folder| {
            (&folder.id, &folder.path, &folder.identity, &folder.git_identity)
        })) {
            return Err(Refusal::WorkspaceChanged);
        }
        let (at, tree_source) = match directory {
            // A caller that names no directory means the project's only one.
            None | Some("root") => {
                let [folder] = ws.folders.as_slice() else { return Err(Refusal::DirectoryRequired) };
                let tree = directory.is_none() && ws.base.is_some();
                (McpPlace::Folder(folder.id.clone()), tree.then(|| folder.path.clone()))
            }
            Some(path) => {
                let path = Dir::new(path);
                let folder = ws.folder_at(&path).map(|folder| McpPlace::Folder(folder.id.clone()));
                (folder.unwrap_or(McpPlace::Path(path)), None)
            }
        };
        let request = McpTeamRequest { workspace: self.workspace.clone(), instance: self.instance.clone(), at, tree_source };
        request.check(state)?;
        Ok(request)
    }

    pub fn mcp_team_site(
        &self,
        state: &State,
        request: McpTeamRequest,
        disk: &FolderUsageDisk,
    ) -> McpTeamSite {
        let ready = || -> Result<_, Refusal> {
            request.check(state)?;
            let project = &state.world.workspaces[&request.workspace];
            let request = request.target(project, disk.inspection.as_ref())?;
            Ok(match self.target_preview_request(state, request, disk) {
                TeamTargetPreview::Ready { checked, users, .. } => McpTeamSite::Ready {
                    cwd: checked.cwd.clone(), site: Site::Checked { checked, users, share: false },
                },
                TeamTargetPreview::UsageUnknown { users } => McpTeamSite::UsageUnknown { users },
                TeamTargetPreview::Refused { refusal } => McpTeamSite::Refused { refusal },
            })
        };
        ready().unwrap_or_else(|refusal| McpTeamSite::Refused { refusal })
    }

    /// Saved pane starts that still disagree with the journal's current binding.
    pub fn share_disputed_paths<'a>(&'a self, state: &'a State) -> impl Iterator<Item = &'a Dir> {
        self.history
            .records
            .iter()
            .flat_map(move |(workspace, records)| {
                records
                    .iter()
                    .filter(|record| self.supports_resume.get(&record.agent) != Some(&false))
                    .flat_map(move |record| {
                        let source = SessionKey {
                            agent: record.agent.clone(),
                            session: record.session_id.clone(),
                        };
                        state
                            .usage
                            .disputed_starts(workspace, &source, record)
                            .into_iter()
                            .flatten()
                    })
            })
    }

    /// Saving an already observed revision need not invalidate a disk read.
    /// The folder inspection uses World and the journal's disputed starts.
    /// Re-evaluate reservations and usage on the latest state.
    pub fn same_target_inputs(&self, before: &State, after: &State) -> bool {
        self.current(before)
            && self.current(after)
            && before.world == after.world
            && self.share_disputed_paths(before).eq(self.share_disputed_paths(after))
    }

    pub fn target_request(
        &self,
        team: Option<TeamId>,
        target: ExistingTeamTarget,
    ) -> TeamTargetRequest {
        TeamTargetRequest {
            workspace: self.workspace.clone(),
            instance: self.instance.clone(),
            team,
            folder_id: self.folder_id.clone(),
            target,
        }
    }

    pub fn target_preview(
        &self,
        state: &State,
        team: Option<TeamId>,
        target: ExistingTeamTarget,
        disk: &FolderUsageDisk,
    ) -> TeamTargetPreview {
        self.target_preview_request(state, self.target_request(team, target), disk)
    }

    fn target_preview_request(
        &self,
        state: &State,
        request: TeamTargetRequest,
        disk: &FolderUsageDisk,
    ) -> TeamTargetPreview {
        if !self.same_revision(state) {
            return TeamTargetPreview::Refused {
                refusal: Refusal::WorkspaceChanged,
            };
        }
        let Some(inspection) = &disk.inspection else {
            let refusal = match request.source(state) {
                Ok(folder) => unavailable(&folder.path),
                Err(refusal) => refusal,
            };
            return TeamTargetPreview::Refused { refusal };
        };
        let checked = match checked_target(state, &request, inspection) {
            Ok(checked) => checked,
            Err(refusal) => return TeamTargetPreview::Refused { refusal },
        };
        let facts = FolderUsageFacts {
            history: Some(&self.history),
            supports_resume: &self.supports_resume,
            inspection: Some(inspection),
            resolved: &disk.resolved,
        };
        let scope = UserScope::All {
            journal_confirmed: disk.journal_confirmed,
            own_team: request.team.as_ref().map(|team| (&request.workspace, team)),
        };
        let used = collect_users(state, scope, &facts, |path, source| {
            if let Some(real) = disk.resolved.get(path) {
                return Some(uses_target(&checked, inspection, real));
            }
            // The receipt proves creation. Only a fresh disk observation can
            // prove that exact checkout's name is absent after disband.
            let UserSource::HistoryOnly { workspace, record } = source else {
                return None;
            };
            let missing = disk.missing.get(path)?;
            let team = record.team_id.as_ref()?;
            let receipt = super::owner(
                state, std::slice::from_ref(team), path, record.branch.as_deref(),
            )?;
            (&receipt.workspace == workspace
                && !state.world.teams.contains_key(team)
                && receipt.ticket.plan.as_ref()?.destination == missing.path
                && receipt.ticket.birth.as_ref()?.checkout.device == missing.device
                && !checked.overlaps_path(path)
                && !checked.overlaps_path(&missing.path))
                .then_some(false)
        });
        let incomplete = used.incomplete;
        let users: Vec<_> = used
            .users
            .into_iter()
            .map(|mut user| {
                if incomplete && matches!(user.user, FolderUser::Session { .. }) {
                    user.team = None;
                }
                user
            })
            .filter(|user| !scope.excludes(&user.workspace, user.team.as_ref()))
            .collect();
        if incomplete {
            return TeamTargetPreview::UsageUnknown { users };
        }
        TeamTargetPreview::Ready {
            checked: Box::new(checked),
            requires_share: !users.is_empty(),
            users,
        }
    }
}

fn checked_git(
    disk: &Observations,
    git: &GitIdentity,
    root: &Dir,
    linked: bool,
) -> Option<TeamTargetCheckout> {
    let registration = if linked {
        Some(disk.linked_ids.get(root)?.key())
    } else {
        None
    };
    let observed = disk.checkout_heads.get(root)?;
    let head = match (&observed.branch, &observed.head) {
        (Some(branch), _) if !branch.is_empty() => TeamTargetHead::Branch {
            name: branch.clone(),
        },
        (None, Some(commit)) if !commit.is_empty() => TeamTargetHead::Detached {
            commit: commit.clone(),
        },
        _ => return None,
    };
    Some(TeamTargetCheckout {
        root: root.clone(),
        common: git.common.clone(),
        common_identity: git.identity.clone(),
        registration,
        head,
    })
}

fn selected_folder<'a>(folder: &ProjectFolder, disk: &'a Observations) -> Option<&'a Selected> {
    let row = disk.selected.first()?;
    (same_folder(folder, row) && row.resolved.as_str().starts_with('/')).then_some(row)
}

fn project_path<'a>(
    project: &'a Workspace,
    path: &Dir,
    disk: &'a Observations,
) -> Result<(&'a str, &'a Selected, &'a Selected), Refusal> {
    let (at, rows) = disk.selected.split_last().ok_or_else(|| unavailable(path))?;
    if at.path != *path || rows.len() != project.folders.len() {
        return Err(unavailable(path));
    }
    let folders = || project.folders.iter().zip(rows);
    if !folders().all(|(folder, row)| same_folder(folder, row)) {
        return Err(Refusal::WorkspaceChanged);
    }
    let mut exact = folders().filter(|(_, row)| row.resolved == at.resolved);
    if let Some((folder, row)) = exact.next() {
        return if exact.next().is_none() { Ok((&folder.id, row, at)) } else { Err(Refusal::WorkspaceChanged) };
    }
    let target = at.git.as_ref().filter(|git| {
        git.root == at.resolved && at.linked && disk.linked_ids.contains_key(&git.root)
    }).ok_or_else(|| unavailable(path))?;
    let mut owners = folders().filter(|(_, row)| row.git.as_ref().is_some_and(|git| {
        git.common == target.common && git.identity == target.identity
    }));
    let (folder, row) = owners.next().ok_or_else(|| unavailable(path))?;
    if owners.next().is_some() {
        return Err(Refusal::WorkspaceChanged);
    }
    Ok((&folder.id, row, at))
}

fn checked_target(
    state: &State,
    request: &TeamTargetRequest,
    disk: &Observations,
) -> Result<CheckedTeamTarget, Refusal> {
    let folder = request.source(state)?;
    let previous = request.previous(state)?;
    let (row, project_directory) = if let ExistingTeamTarget::ProjectPath { path } = &request.target {
        let (id, row, at) = project_path(&state.world.workspaces[&request.workspace], path, disk)?;
        if id != folder.id { return Err(Refusal::WorkspaceChanged); }
        (row, Some(at))
    } else {
        (selected_folder(folder, disk).ok_or_else(|| unavailable(&folder.path))?, None)
    };
    let mut registration = None;
    let (cwd, resolved, git) = match &request.target {
        ExistingTeamTarget::ProjectPath { path } => {
            let at = project_directory.filter(|at| at.resolved.as_str().starts_with('/')).ok_or_else(|| unavailable(path))?;
            let git = at.git.as_ref().map(|git| {
                checked_git(disk, git, &git.root, at.linked).ok_or_else(|| unavailable(path))
            }).transpose()?;
            if row.resolved == at.resolved {
                (row.path.clone(), row.resolved.clone(), git)
            } else {
                registration = match (&row.git, &git) {
                    (Some(source), Some(checkout)) if source.common == checkout.common && checkout.root == at.resolved => {
                        checkout.registration.clone()
                    }
                    _ => None,
                };
                if registration.is_none() {
                    return Err(unavailable(path));
                }
                // Recheck the requested alias, but start and save a linked team at its registered path.
                (at.resolved.clone(), at.resolved.clone(), git)
            }
        }
        ExistingTeamTarget::Main => {
            if disk.selected.len() != 1 { return Err(unavailable(&row.path)); }
            let git = if let Some(git) = &row.git {
                Some(
                    checked_git(disk, git, &git.root, row.linked)
                        .ok_or_else(|| unavailable(&row.path))?,
                )
            } else {
                if disk.linked.iter().any(|tree| tree.overlaps(&row.resolved)) {
                    return Err(unavailable(&row.path));
                }
                None
            };
            (row.path.clone(), row.resolved.clone(), git)
        }
        ExistingTeamTarget::Linked { path, registration: shown } => {
            let git = row
                .git
                .as_ref()
                .and_then(|git| checked_git(disk, git, path, true))
                .ok_or_else(|| unavailable(path))?;
            if disk.selected.len() != 1 || (shown.is_some() && *shown != git.registration) {
                return Err(unavailable(path));
            }
            registration = Some(git.registration.clone().ok_or_else(|| unavailable(path))?);
            (path.clone(), path.clone(), Some(git))
        }
    };
    let reading = Reading::live(state);
    if reading.folder_leaving(&cwd)
        || reading.folder_leaving(&resolved)
        || managed::reserved(state, &resolved)
        || create::reserved(state, &resolved)
    {
        return Err(Refusal::LocationHeld);
    }
    Ok(CheckedTeamTarget {
        request: request.clone(),
        previous,
        folder: row.path.clone(),
        resolved_folder: row.resolved.clone(),
        directory_key: project_directory.map(Selected::directory_key),
        directory_identity: project_directory.and_then(|at| at.identity.clone()),
        source: TeamSource { folder_id: folder.id.clone(), registration },
        folder_key: row.directory_key(),
        folder_identity: row.identity.clone(),
        cwd,
        resolved,
        git,
    })
}

// These paths are canonical. Keep case distinctions present on disk.
fn contains(root: &Dir, path: &Dir) -> bool {
    path.as_str()
        .strip_prefix(root.as_str().trim_end_matches('/'))
        .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
}

fn uses_target(checked: &CheckedTeamTarget, disk: &Observations, path: &Dir) -> bool {
    let Some(git) = &checked.git else {
        return contains(&checked.resolved, path);
    };
    let root = &git.root;
    contains(root, path)
        && !disk
            .checkout_heads
            .keys()
            .any(|other| other != root && contains(root, other) && contains(other, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        command::Revision,
        doors::CheckoutHead,
        ids::{AskId, PaneId},
        machine::{
            migration::{RecordedStart, SessionHistory},
            start::{Slot, StartDirectory, StartFacts, StartFolder, StartPane, StartWorkspace},
            update, Event, Load,
        },
        model::StartIdle,
        world::{DeckFacts, PaneFacts, TeamAtFacts, TeamFacts, WorkspaceFacts},
    };
    use std::collections::BTreeMap;

    #[test]
    fn checkout_proof_tracks_a_branch_name_or_a_detached_commit() {
        let git = GitIdentity {
            root: Dir::new("/kernel"),
            common: Dir::new("/kernel/.git"),
            identity: None,
        };
        let mut disk = Observations::default();
        let proof = |disk: &Observations| checked_git(disk, &git, &git.root, false);
        assert!(proof(&disk).is_none());

        let mut head = |branch: Option<&str>, commit: Option<&str>| {
            disk.checkout_heads.insert(
                git.root.clone(),
                CheckoutHead {
                    branch: branch.map(str::to_owned),
                    head: commit.map(str::to_owned),
                },
            );
            proof(&disk).unwrap()
        };
        let unborn = head(Some("main"), None);
        assert_eq!(
            unborn.head,
            TeamTargetHead::Branch {
                name: "main".into()
            }
        );
        assert_eq!(unborn, head(Some("main"), Some("abc")));
        assert_ne!(unborn, head(Some("other"), Some("abc")));
        let detached = head(None, Some("abc"));
        assert_eq!(
            detached.head,
            TeamTargetHead::Detached {
                commit: "abc".into()
            }
        );
        assert_ne!(detached, head(None, Some("def")));
    }

    #[test]
    fn a_saved_panel_disputes_the_older_owner_at_the_same_path() {
        let workspace = WorkspaceId("mi-pad".into());
        let previous = TeamId("old".into());
        let current = TeamId("current".into());
        let pane = PaneId(1);
        let folder = ProjectFolder {
            id: "kernel".into(), path: Dir::new("/kernel"), identity: None, git_identity: None, session_origins: None, common: None,
        };
        let path = folder.path.clone();
        let alias = path.as_str().to_owned();
        let key = SessionKey {
            agent: "cli".into(),
            session: "lead".into(),
        };
        let deck = DeckFacts {
            workspaces: vec![WorkspaceFacts {
                id: workspace.clone(),
                name: "Mi Pad".into(),
                folders: vec![folder.clone()],
                worktree_base: None,
                mark: None,
                archived: false,
                archiving: false,
                teams: [(&previous, "/k0"), (&current, "/k0-new")]
                    .into_iter()
                    .map(|(id, cwd)| TeamFacts {
                        common: None,
                        id: id.clone(),
                        at: TeamAtFacts::Attached {
                            cwd: Dir::new(cwd),
                            branch: None,
                        },
                    })
                    .collect(),
                panes: vec![PaneFacts {
                    id: pane,
                    team: current.clone(),
                    start: Some(path.clone()),
                    remote: false,
                    suspended: true,
                }],
            }],
        };
        let starts = StartFacts {
            seq: 1,
            deck_rev: Revision(0),
            active: Some(workspace.clone()),
            catalog_ready: true,
            context_ready: true,
            workspaces: BTreeMap::from([(
                workspace.clone(),
                StartWorkspace {
                    archived: None,
                    folders: BTreeMap::from([(
                        folder.id.clone(),
                        StartFolder { cwd: alias.clone(), assigned_at: Revision(0) },
                    )]),
                    assigned_at: Revision(0),
                    instance: "mi-pad#1".into(),
                    teams: BTreeMap::from([(
                        previous.clone(),
                        StartDirectory {
                            cwd: "/k0".into(),
                            assigned_at: Revision(0),
                            source: None,
                        },
                    )]),
                },
            )]),
            panes: BTreeMap::from([(
                pane,
                StartPane {
                    workspace: workspace.clone(),
                    instance: "mi-pad#1".into(),
                    team: current.clone(),
                    assignment_uuid: None,
                    agent: key.agent.clone(),
                    available: true,
                    supports_resume: true,
                    remote: false,
                    cwd: Some(path.clone()),
                    idle: StartIdle::Ready,
                    conversation: Some(key.clone()),
                    bound: true,
                    choice: None,
                    input: 1,
                    size_epoch: 1,
                    plan: None,
                    slot: Slot::Empty,
                },
            )]),
        };
        let state = update(
            &State::start(vec![]),
            Event::Handshake {
                ask: AskId(1),
                deck,
                load: Load::Loaded,
                starts: Some(starts),
            },
        )
        .state
        .unwrap();
        let mut read = FolderUsageRead {
            page: 0,
            seq: 1,
            workspace: workspace.clone(),
            instance: "mi-pad#1".into(),
            folder_id: folder.id,
            journal_lines: Some(1),
            supports_resume: BTreeMap::new(),
            history: SessionHistory {
                records: BTreeMap::from([(
                    workspace.clone(),
                    vec![RecordedStart {
                        agent: key.agent.clone(),
                        session_id: key.session.clone(),
                        cwd: alias,
                        branch: None,
                        team_id: Some(previous.clone()),
                        bound_at: None,
                    }],
                )]),
                garbage: 0,
                foreign: 0,
                ambiguous: vec![],
            },
        };
        let disk = FolderUsageDisk {
            inspection: Some(Observations {
                selected: vec![Selected {
                    path: path.clone(),
                    resolved: path.clone(),
                    key: (1, 2),
                    id: "selection".into(),
                    identity: None,
                    git: None,
                    linked: false,
                }],
                ..Default::default()
            }),
            resolved: [path.clone(), Dir::new("/k0"), Dir::new("/k0-new")]
                .into_iter()
                .map(|dir| (dir.clone(), dir))
                .collect(),
            journal_confirmed: true,
            missing: BTreeMap::new(),
        };
        let uncertain = read.target_preview(
            &state,
            Some(previous.clone()),
            ExistingTeamTarget::Main,
            &disk,
        );
        assert_eq!(
            uncertain,
            TeamTargetPreview::UsageUnknown {
                users: vec![LocationUser {
                    workspace: workspace.clone(),
                    team: None,
                    user: FolderUser::Session {
                        conversation: key,
                        path
                    },
                }]
            }
        );

        read.history.records.get_mut(&workspace).unwrap()[0].team_id = Some(current.clone());
        assert!(
            matches!(read.target_preview(&state, Some(previous), ExistingTeamTarget::Main, &disk),
                TeamTargetPreview::Ready { users, requires_share: true, .. }
                if matches!(users.as_slice(), [LocationUser { team: Some(team), user: FolderUser::Pane { .. }, .. }] if team == &current)
            )
        );
    }
}
