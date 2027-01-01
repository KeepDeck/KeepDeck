//! A team's next start in an existing directory. The checked choice is a
//! value the caller can compare with a fresh preview before applying it.
use super::{
    folder_usage::{collect_users, same_folder, same_folder_identity, LocationUser, UserScope, UserSource},
    FolderUsageDisk, FolderUsageFacts, FolderUsageRead, FolderUser,
};
use crate::domain::{
    command::TeamSource,
    dir::Dir,
    doors::{FolderCheck, Inspection, InspectionError, LinkedKey, Observations, Selected},
    ids::{TeamId, WorkspaceId},
    machine::{capture, create, managed, project, roots, snapshot::Reading, State},
    model::{Refusal, SessionKey, Site},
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
    /// A directory chosen by path, without guessing a source folder.
    ProjectPath { path: Dir },
    /// The person consented to add this folder with the new team.
    Attach { path: String },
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub attach: Option<Box<ProjectFolder>>,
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

impl TeamTargetRequest {
    // Older pickers name a folder or supply a registration. Resolve their
    // path here. The proof of membership is the same for every caller.
    pub(crate) fn path(&self, state: &State) -> Result<Dir, Refusal> {
        let project = bound(state, &self.workspace, &self.instance)?;
        let path = match &self.target {
            ExistingTeamTarget::Main => project.folder(&self.folder_id).ok_or(Refusal::WorkspaceChanged)?.path.clone(),
            ExistingTeamTarget::Linked { path, .. } | ExistingTeamTarget::ProjectPath { path } => path.clone(),
            ExistingTeamTarget::Attach { path } => {
                if self.team.is_some() {
                    return Err(Refusal::WorkspaceChanged);
                }
                Dir::new(path)
            },
        };
        match path.as_str() {
            "" | "root" => Err(Refusal::DirectoryRequired),
            s if !s.starts_with('/') => Err(Refusal::RelativeCwd),
            _ if project.folders.is_empty() && !self.attaching() => Err(unavailable(&path)),
            _ => Ok(path),
        }
    }

    pub(crate) fn attaching(&self) -> bool {
        matches!(self.target, ExistingTeamTarget::Attach { .. })
    }

    fn addition(&self, state: &State) -> Result<Option<Box<project::Pending>>, Refusal> {
        let ExistingTeamTarget::Attach { path } = &self.target else { return Ok(None) };
        project::add(state, &self.workspace, state.page, self.instance.clone(), path.clone(), None).map(Some)
    }

    pub fn inspection(&self, state: &State) -> Result<FolderCheck, Refusal> {
        let path = self.path(state)?;
        if let Some(pending) = self.addition(state)? {
            return Ok(*pending.check);
        }
        Ok(FolderCheck {
            paths: vec![path],
            known: state.world.folders().cloned().collect(),
            bases: Vec::new(),
        })
    }

    fn previous(&self, state: &State) -> Result<Option<PreviousTeamTarget>, Refusal> {
        self.team
            .as_ref()
            .map(|team| previous_target(state, &self.workspace, team))
            .transpose()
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
    /// The page captured the project before its first wait. The current
    /// common directory comes from the host, never from that snapshot.
    fn mcp_project<'a>(&self, state: &'a State, folders: &[ProjectFolder]) -> Result<&'a Workspace, Refusal> {
        let ws = bound(state, &self.workspace, &self.instance)?;
        if self.page != state.page || ws.folders.len() != folders.len()
            || !ws.folders.iter().all(|folder| folders.iter().any(|saved| {
                folder.id == saved.id && folder.path == saved.path
                    && folder.identity == saved.identity && folder.git_identity == saved.git_identity
            }))
        {
            return Err(Refusal::WorkspaceChanged);
        }
        Ok(ws)
    }

    fn listing_project<'a>(&self, state: &'a State, folders: &[ProjectFolder]) -> Option<&'a Workspace> {
        let project = self.mcp_project(state, folders).ok()?;
        let live = state.live_roots().0.get(&self.workspace)?;
        (self.same_revision(state) && !project::detaching(state, &self.workspace)
            && project.folders.iter().all(|folder| live.folders.contains_key(&folder.id)))
            .then_some(project)
    }

    /// One inspection per source keeps its registrations together. An
    /// unavailable folder must not hide another repository's worktrees.
    pub fn mcp_worktree_checks(&self, state: &State, folders: &[ProjectFolder]) -> Option<Vec<FolderCheck>> {
        let project = self.listing_project(state, folders)?;
        Some(project.folders.iter().map(|folder| FolderCheck {
            paths: vec![folder.path.clone()], known: Vec::new(), bases: Vec::new(),
        }).collect())
    }

    /// Advertise only verified registrations selectable by path. Exact
    /// attachments already appear in folders. Share is decided at launch.
    pub fn mcp_worktrees(&self, state: &State, folders: &[ProjectFolder], disks: &[Inspection]) -> Option<Vec<Dir>> {
        let project = self.listing_project(state, folders)?;
        if disks.len() != project.folders.len() || disks.iter().any(|disk| matches!(disk, Err(InspectionError::Busy))) {
            return None;
        }
        let observed = disks.iter().filter_map(|disk| disk.as_ref().ok());
        let rows = observed.clone().flat_map(|disk| &disk.selected);
        let mut paths = std::collections::BTreeSet::new();
        for disk in observed {
            let [row] = disk.selected.as_slice() else { return None };
            let Some(git) = &row.git else { continue };
            let Ok((_, owner)) = linked_source(project.folders.iter(), git, &row.path, rows.clone()) else { continue };
            if owner != row {
                continue;
            }
            for (root, id) in &disk.linked_ids {
                let key = (id.checkout.device, id.checkout.inode);
                if root.as_str().starts_with('/') && project.folder_at(root).is_none()
                    && !rows.clone().any(|other| other.key == key)
                    && checked_git(disk, git, root, true).is_some()
                    && !target_held(state, root, root)
                {
                    paths.insert(root.clone());
                }
            }
        }
        Some(paths.into_iter().collect())
    }

    pub fn mcp_team_request(
        &self,
        state: &State,
        folders: &[ProjectFolder],
        directory: Option<&str>,
    ) -> Result<TeamTargetRequest, Refusal> {
        let raw = directory.ok_or(Refusal::DirectoryRequired)?;
        let path = Dir::new(raw);
        if matches!(path.as_str(), "" | "root") {
            return Err(Refusal::DirectoryRequired);
        }
        if raw.trim_end_matches('/') != path.as_str().trim_end_matches('/') {
            return Err(Refusal::FolderUnavailable { path: raw.into() });
        }
        self.mcp_project(state, folders)?;
        let request = self.target_request(None, ExistingTeamTarget::ProjectPath { path });
        request.path(state)?;
        Ok(request)
    }

    pub fn mcp_team_site(
        &self,
        state: &State,
        request: TeamTargetRequest,
        disk: &FolderUsageDisk,
    ) -> McpTeamSite {
        match self.target_preview_request(state, request, disk) {
            TeamTargetPreview::Ready { checked, users, .. } => McpTeamSite::Ready {
                cwd: checked.cwd.clone(), site: Site::Checked { checked, users, share: false },
            },
            TeamTargetPreview::UsageUnknown { users } => McpTeamSite::UsageUnknown { users },
            TeamTargetPreview::Refused { refusal } => McpTeamSite::Refused { refusal },
        }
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
            let refusal = match request.path(state) {
                Ok(path) => unavailable(&path),
                Err(refusal) => refusal,
            };
            return TeamTargetPreview::Refused { refusal };
        };
        let checked = match checked_target(state, request, inspection) {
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
            own_team: checked.request.team.as_ref().map(|team| (&checked.request.workspace, team)),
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

/// A linked picker row names its source. Without one, prefer an exact
/// attachment and otherwise require one unambiguous repository match.
fn project_path<'a>(
    project: &'a Workspace,
    request: &TeamTargetRequest,
    at: &'a Selected,
    disk: &'a Observations,
) -> Result<(&'a ProjectFolder, &'a Selected), Refusal> {
    let unavailable = || unavailable(&at.path);
    let ambiguous = || Refusal::AmbiguousDirectory { path: at.path.as_str().to_owned() };
    let candidates = project.folders.iter().filter(|folder| {
        !matches!(request.target, ExistingTeamTarget::Linked { .. }) || folder.id == request.folder_id
    });
    let mut exact = candidates.clone().filter(|folder| {
        folder.path == at.path || disk.known_keys.get(&folder.path) == Some(&at.key)
    });
    if let Some(folder) = exact.next() {
        if exact.next().is_some() {
            return Err(ambiguous());
        }
        if !same_folder_identity(folder, at.identity.as_deref(), at.git.as_ref()) {
            return Err(unavailable());
        }
        return Ok((folder, at));
    }

    let target = at.git.as_ref().filter(|git| at.linked && git.root == at.resolved)
        .ok_or_else(unavailable)?;
    linked_source(candidates, target, &at.path, disk.selected.iter())
}

fn linked_source<'a>(
    candidates: impl Iterator<Item = &'a ProjectFolder>,
    target: &GitIdentity,
    path: &Dir,
    rows: impl Iterator<Item = &'a Selected> + Clone,
) -> Result<(&'a ProjectFolder, &'a Selected), Refusal> {
    let unavailable = || unavailable(path);
    let row_for = |folder: &ProjectFolder| rows.clone().find(|row| row.path == folder.path);
    let mut owners = candidates.filter(|folder| {
        // A missing or replaced source cannot silently break a tie.
        folder.common.as_ref() == Some(&target.common)
            || folder.git_identity.as_ref().is_some_and(|git| git.common == target.common)
            || row_for(folder).and_then(|row| row.git.as_ref()).is_some_and(|git| git.common == target.common)
    });
    let folder = owners.next().ok_or_else(unavailable)?;
    if owners.next().is_some() {
        return Err(Refusal::AmbiguousDirectory { path: path.as_str().to_owned() });
    }
    let row = row_for(folder).filter(|row| same_folder(folder, row)
        && row.git.as_ref().is_some_and(|git| git.common == target.common && git.identity == target.identity))
        .ok_or_else(unavailable)?;
    Ok((folder, row))
}

fn target_held(state: &State, cwd: &Dir, resolved: &Dir) -> bool {
    let reading = Reading::live(state);
    reading.folder_leaving(cwd)
        || reading.folder_leaving(resolved)
        || managed::reserved(state, resolved)
        || create::reserved(state, resolved)
}

fn checked_target(
    state: &State,
    mut request: TeamTargetRequest,
    disk: &Observations,
) -> Result<CheckedTeamTarget, Refusal> {
    let path = &request.path(state)?;
    let previous = request.previous(state)?;
    let at = disk.selected.last().filter(|row| row.path == *path && row.resolved.as_str().starts_with('/'))
        .ok_or_else(|| unavailable(path))?;
    let workspace = &state.world.workspaces[&request.workspace];
    let attach = if let Some(pending) = request.addition(state)? {
        if at.linked {
            return Err(Refusal::LinkedFolder { path: path.as_str().to_owned() });
        }
        let mut folder = project::validate(state, &request.workspace, &pending, disk, None)?
            .pop().ok_or(Refusal::WorkspaceChanged)?;
        // Inspections mint fresh ids. Keep the one offered by the preview,
        // after checking the new observation against the current project.
        if !request.folder_id.is_empty() {
            if workspace.folder(&request.folder_id).is_some() {
                return Err(Refusal::WorkspaceChanged);
            }
            folder.id.clone_from(&request.folder_id);
        }
        Some(Box::new(folder))
    } else {
        None
    };
    let (folder, row) = match attach.as_deref() {
        Some(folder) => (folder, at),
        None => project_path(workspace, &request, at, disk)?,
    };
    let git = if let Some(git) = &at.git {
        if at.linked && at.resolved == git.root && !disk.linked_ids.get(&git.root)
            .is_some_and(|id| (id.checkout.device, id.checkout.inode) == at.key)
        {
            return Err(unavailable(path));
        }
        Some(checked_git(disk, git, &git.root, at.linked).ok_or_else(|| unavailable(path))?)
    } else {
        if at.linked || disk.linked.iter().any(|tree| tree.overlaps(&at.resolved)) {
            return Err(unavailable(path));
        }
        None
    };
    let resolved = at.resolved.clone();
    let (cwd, registration) = if row.resolved == resolved {
        (folder.path.clone(), None)
    } else {
        let registration = git.as_ref().and_then(|git| git.registration.clone()).ok_or_else(|| unavailable(path))?;
        (resolved.clone(), Some(registration))
    };
    if let ExistingTeamTarget::Linked { registration: shown, .. } = &request.target {
        if registration.is_none() || (shown.is_some() && *shown != registration) {
            return Err(unavailable(path));
        }
    }
    request.folder_id.clone_from(&folder.id);
    if target_held(state, &cwd, &resolved) {
        return Err(Refusal::LocationHeld);
    }
    Ok(CheckedTeamTarget {
        request,
        previous,
        folder: folder.path.clone(),
        resolved_folder: row.resolved.clone(),
        directory_key: Some(at.directory_key()),
        directory_identity: at.identity.clone(),
        source: TeamSource { folder_id: folder.id.clone(), registration },
        folder_key: row.directory_key(),
        folder_identity: row.identity.clone(),
        attach,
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
