//! A project is one deck write. Check the entire selection before exposing
//! any folder, then hold every folder until the page confirms its revision.
use super::queries::{
    ChangeCheck, FolderChange, FolderChangeAction, FolderChangeDisk, FolderChangePlan, FolderUsage,
    FolderUsageRead,
};
use super::{answer_op, create, finish, managed, Fx, Kind, Op, State};
use crate::domain::command::{Cmd, Outcome, TeamSource, WorkspaceDraft};
use crate::domain::dir::Dir;
use crate::domain::doors::{FolderCheck, Inspection, InspectionError, Observations, Selected};
use crate::domain::ids::{AskId, CommandId, OpId, TeamId, WorkspaceId};
use crate::domain::model::{Answer, Minted, Refusal};
use crate::domain::world::{ProjectFolder, TeamAt, Workspace, World};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    action: Action,
    page: u64,
    pub(super) check: Box<FolderCheck>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Action {
    Create {
        name: String,
        base: Option<Dir>,
    },
    Add {
        instance: String,
        resolved: Option<Dir>,
    },
}

impl Pending {
    pub(super) fn adding(&self) -> bool {
        matches!(self.action, Action::Add { .. })
    }
}

fn bases(state: &State, base: Option<Dir>) -> Vec<Dir> {
    state
        .world
        .workspaces
        .values()
        .filter_map(|ws| ws.base.clone())
        .chain(base)
        .collect()
}

fn selection(paths: Vec<String>) -> Result<Vec<Dir>, Refusal> {
    if paths.iter().any(|path| path.trim().is_empty()) {
        return Err(Refusal::BlankCwd);
    }
    let mut selected = Vec::new();
    for path in paths {
        let dir = Dir::new(&path);
        if !dir.as_str().starts_with('/') {
            return Err(Refusal::RelativeCwd);
        }
        // Never open a neighbouring directory by trimming its name.
        if dir.as_str().trim_end_matches('/') != path.trim_end_matches('/') {
            return Err(Refusal::FolderUnavailable { path });
        }
        selected.push(dir);
    }
    Ok(selected)
}

fn current(state: &State, workspace: &WorkspaceId, page: u64, instance: &str) -> bool {
    // Live roots already confirm the project's stay on this page.
    page == state.page
        && state
            .live_roots()
            .0
            .get(workspace)
            .is_some_and(|root| root.instance == instance)
}

pub(super) fn add(
    state: &State,
    workspace: &WorkspaceId,
    page: u64,
    instance: String,
    path: String,
    resolved: Option<Dir>,
) -> Result<Box<Pending>, Refusal> {
    if !current(state, workspace, page, &instance) {
        return Err(Refusal::WorkspaceChanged);
    }
    let check = Box::new(FolderCheck {
        paths: selection(vec![path])?,
        known: state.world.folders().cloned().collect(),
        bases: bases(state, None),
    });
    Ok(Box::new(Pending {
        action: Action::Add { instance, resolved },
        page,
        check,
    }))
}

fn saved_folders(ws: &Workspace) -> Vec<ProjectFolder> {
    ws.folders
        .iter()
        .cloned()
        .map(|mut row| {
            // Current Git discovery is host-only, independent of the saved binding.
            row.common = None;
            row
        })
        .collect()
}

pub(super) fn detaching(state: &State, workspace: &WorkspaceId) -> bool {
    state
        .ops
        .values()
        .any(|op| &op.workspace == workspace && matches!(op.kind, Kind::EditFolders { .. }))
}

/// The folder is on its way in or out. World reserves an addition before the
/// deck has saved it, and a change can reserve a second row of the same id
/// beside the one it retires: until Saved neither confers anything.
pub(super) fn unsettled(state: &State, workspace: &WorkspaceId, folder: &ProjectFolder) -> bool {
    let reserved = || state.world.workspaces.get(workspace).is_some_and(|ws| ws.folders.last() == Some(folder));
    state.ops.values().filter(|op| &op.workspace == workspace).any(|op| match &op.kind {
        Kind::AddFolder => reserved(),
        Kind::EditFolders { change: Some(change), checked_page } => {
            change.plan.action != FolderChangeAction::Add && change.plan.from.id == folder.id
                || checked_page.is_some() && reserved()
        }
        Kind::EditFolders { change: None, .. } => {
            matches!(op.sent.first().map(|sent| &sent.cmd), Some(Cmd::DetachFolder { folder_id, .. }) if folder_id == &folder.id)
        }
        _ => false,
    })
}

fn hold_bindings(
    state: &State,
    workspace: &WorkspaceId,
    removing: Option<&str>,
) -> Result<(), Refusal> {
    let ws = &state.world.workspaces[workspace];
    // A seat can already be in the deck before Applied puts it in World.
    // Take the project before asking its owner for a fresh journal index.
    let writing = removing
        .and_then(|id| ws.folder(id))
        .is_some_and(|folder| {
            state.writers.values().any(|writer| {
                &writer.workspace == workspace
                    && (writer.dir.as_ref() == Some(&folder.path) || writer.through.as_ref() == Some(&folder.id))
            })
        });
    if writing
        || state.ops.values().any(|op| {
            &op.workspace == workspace
                && !matches!(op.kind, Kind::Start { .. } | Kind::Resume { .. }) && !op.left_team()
        })
    {
        return Err(Refusal::Busy);
    }
    Ok(())
}

pub(super) fn detach(
    state: &State,
    workspace: &WorkspaceId,
    page: u64,
    instance: String,
    folder_id: String,
) -> Result<Cmd, Refusal> {
    let ws = &state.world.workspaces[workspace];
    if !current(state, workspace, page, &instance) || ws.folder(&folder_id).is_none() {
        return Err(Refusal::WorkspaceChanged);
    }
    hold_bindings(state, workspace, Some(&folder_id))?;
    Ok(Cmd::DetachFolder {
        workspace: workspace.clone(),
        instance: Some(instance),
        expected: saved_folders(ws),
        folder_id,
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    plan: Box<FolderChangePlan>,
    pending: Box<Pending>,
}

// World owns the attached paths. Only what the deck keeps of a team's
// directory tells one verified as the folder from another at the same path.
fn moved_teams(state: &State, plan: &FolderChangePlan) -> Result<Vec<TeamId>, Refusal> {
    let facts = state
        .starts
        .facts
        .as_ref()
        .filter(|facts| facts.seq == plan.seq)
        .and_then(|facts| facts.workspaces.get(&plan.workspace))
        .ok_or(Refusal::WorkspaceChanged)?;
    let live = &state.live_roots().0[&plan.workspace];
    let workspace = &state.world.workspaces[&plan.workspace];
    if facts.teams.len() != live.teams.len() {
        return Err(Refusal::WorkspaceChanged);
    }
    let mut moved = Vec::new();
    for (id, team) in &state.world.teams {
        if team.workspace != plan.workspace {
            continue;
        }
        let TeamAt::Attached { cwd, .. } = &team.at else {
            continue;
        };
        if !live.teams.contains_key(id) {
            return Err(Refusal::WorkspaceChanged);
        }
        let Some(TeamSource { folder_id: folder, registration: None }) = &facts.teams[id].source else {
            continue;
        };
        if workspace
            .folder(folder)
            .is_none_or(|row| row.path != *cwd)
        {
            return Err(Refusal::WorkspaceChanged);
        }
        if folder == &plan.from.id {
            moved.push(id.clone());
        }
    }
    Ok(moved)
}

pub(super) fn relinking_team(state: &State, workspace: &WorkspaceId, team: &TeamId) -> bool {
    state.ops.values().any(|op| {
        &op.workspace == workspace
            && matches!(
                op.sent.first().map(|sent| &sent.cmd),
                Some(Cmd::ChangeFolder { moved_teams: Some(teams), .. }) if teams.contains(team)
            )
    })
}

pub(super) fn change(
    state: &State,
    mut plan: Box<FolderChangePlan>,
    id: Option<String>,
    resolved: Option<Dir>,
) -> Result<(Box<Change>, Cmd), Refusal> {
    let pending = add(
        state,
        &plan.workspace,
        plan.page,
        plan.instance.clone(),
        plan.selected.path.as_str().to_owned(),
        resolved,
    )?;
    let expected = saved_folders(&state.world.workspaces[&plan.workspace]);
    let index = expected
        .iter()
        .position(|row| row == &plan.from)
        .ok_or(Refusal::WorkspaceChanged)?;
    // Inspection ids are provisional. A move keeps the original binding,
    // a different object gets one fresh id for the whole operation.
    let moved_teams = match plan.action {
        FolderChangeAction::Relink => {
            plan.selected.id.clone_from(&expected[index].id);
            Some(moved_teams(state, &plan)?)
        }
        FolderChangeAction::Add | FolderChangeAction::Replace => {
            plan.selected.id = id
                .filter(|value| !value.is_empty() && expected.iter().all(|row| row.id != *value))
                .ok_or(Refusal::Busy)?;
            None
        }
    };
    let mut target = expected.clone();
    let removing = if plan.action == FolderChangeAction::Add {
        target.push(plan.selected.clone());
        None
    } else {
        target[index] = plan.selected.clone();
        Some(plan.from.id.as_str())
    };
    hold_bindings(state, &plan.workspace, removing)?;
    let cmd = Cmd::ChangeFolder {
        workspace: plan.workspace.clone(),
        instance: Some(plan.instance.clone()),
        folder_id: plan.from.id.clone(),
        expected,
        target,
        moved_teams,
    };
    Ok((Box::new(Change { plan, pending }), cmd))
}

impl State {
    /// The candidate comes only from the operation owning this command.
    pub fn folder_change_candidate(
        &self,
        id: CommandId,
        read: &FolderUsageRead,
    ) -> Option<&FolderCheck> {
        let op = self.ops.get(&id.op)?;
        let Kind::EditFolders {
            change: Some(change),
            ..
        } = &op.kind
        else {
            return None;
        };
        let sent = op.sent.get(id.index as usize)?;
        let plan = &change.plan;
        (matches!(sent.cmd, Cmd::ChangeFolder { .. })
            && !sent.answered()
            && plan.workspace == read.workspace
            && plan.page == read.page
            && plan.instance == read.instance
            && plan.from.id == read.folder_id
            && read.current_for_detach(self))
        .then_some(&change.pending.check)
    }
}

pub(super) enum Check {
    Detach(FolderUsage),
    Change(Box<FolderChangeDisk>),
}

impl Change {
    fn verify(
        &self,
        state: &State,
        read: &FolderUsageRead,
        disk: FolderChangeDisk,
    ) -> Result<ProjectFolder, Refusal> {
        let check = ChangeCheck::held(read, self.plan.from.clone(), self.pending.clone());
        // Keep the inspection's unique id only for the temporary reservation.
        // The saved binding retains its own id while both paths are protected.
        let reservation = disk
            .candidate
            .as_ref()
            .ok()
            .and_then(|facts| facts.selected.first())
            .map(|row| row.id.clone());
        let FolderChange::Plan { mut plan } =
            check.answer(state, &disk.usage, disk.candidate, &disk.worktree_links)?
        else {
            return Err(Refusal::WorkspaceChanged);
        };
        plan.selected.id.clone_from(&self.plan.selected.id);
        if plan != self.plan {
            return Err(Refusal::WorkspaceChanged);
        }
        if plan.action == FolderChangeAction::Relink {
            plan.selected.id = reservation.ok_or(Refusal::WorkspaceChanged)?;
        }
        Ok(plan.selected)
    }
}

/// Only the host supplies usage, read for this command while the binding
/// is held. Page activation invalidates a check even at the same revision.
pub(super) fn begin_edit(
    state: &mut State,
    ask: AskId,
    id: CommandId,
    read: &FolderUsageRead,
    check: Check,
    fx: &mut Fx,
) {
    let changed = || Answer::refused(Refusal::WorkspaceChanged);
    if !read.current_for_detach(state) {
        return fx.answer(ask, changed());
    }
    let Some(op) = state.ops.get(&id.op) else {
        return fx.answer(ask, changed());
    };
    let Kind::EditFolders {
        checked_page,
        change,
    } = &op.kind
    else {
        return fx.answer(ask, changed());
    };
    let Some(sent) = op.sent.get(id.index as usize) else {
        return fx.answer(ask, changed());
    };
    let (workspace, instance, folder_id) = match &sent.cmd {
        Cmd::DetachFolder {
            workspace,
            instance,
            folder_id,
            ..
        }
        | Cmd::ChangeFolder {
            workspace,
            instance,
            folder_id,
            ..
        } => (workspace, instance, folder_id),
        _ => return fx.answer(ask, changed()),
    };
    if sent.answered()
        || *checked_page == Some(read.page)
        || change.is_some() && instance.is_none()
        || workspace != &read.workspace
        || folder_id != &read.folder_id
        || instance.as_ref().is_some_and(|i| i != &read.instance)
    {
        return fx.answer(ask, changed());
    }
    let result = match (change, check) {
        (Some(change), Check::Change(disk)) => change.verify(state, read, *disk).map(Some),
        (None, Check::Detach(usage)) => match usage {
            FolderUsage::Free => Ok(None),
            FolderUsage::InUse { .. } => Err(Refusal::LocationHeld),
            FolderUsage::Unknown { .. } => Err(Refusal::FolderUnavailable {
                path: state.world.workspaces[workspace]
                    .folder(folder_id)
                    .expect("held folder")
                    .path
                    .as_str()
                    .to_owned(),
            }),
            FolderUsage::Missing => Err(Refusal::WorkspaceChanged),
        },
        _ => return fx.answer(ask, changed()),
    };
    let op = state.ops.get_mut(&id.op).expect("held edit");
    match result {
        Ok(folder) => {
            if let Some(folder) = folder {
                // Both paths must survive cleanup until Saved. Only the
                // original list can confer rights during this interval.
                state
                    .world
                    .workspaces
                    .get_mut(&op.workspace)
                    .expect("held project")
                    .folders
                    .push(observed(folder));
            }
            if let Kind::EditFolders { checked_page, .. } = &mut op.kind {
                *checked_page = Some(read.page);
            }
            fx.answer(
                ask,
                Answer::Accepted {
                    op: id.op,
                    minted: Minted::default(),
                },
            );
        }
        Err(refusal) => {
            fx.answer(ask, Answer::refused(refusal.clone()));
            answer_op(op, fx, Answer::refused(refusal));
            finish(state, id.op);
        }
    }
}

pub(super) fn begin_create(
    state: &mut State,
    workspace: WorkspaceId,
    ask: AskId,
    name: String,
    folders: Vec<String>,
    base: Option<Dir>,
) -> Result<(), Refusal> {
    let selected = selection(folders)?;
    let name = match name.trim() {
        "" => return Err(Refusal::ProjectNameRequired),
        name => name,
    }
    .to_owned();
    let base = base.filter(|dir| !dir.as_str().is_empty());
    let id = state.mint_op();
    let op = if selected.is_empty() && base.is_none() {
        let mut op = Op::new(workspace, ask, false, Kind::CreateWorkspace);
        reserve_workspace(&mut state.world, &mut op, name, base, Vec::new());
        op
    } else {
        let pending = Pending {
            action: Action::Create { name, base: base.clone() },
            check: Box::new(FolderCheck {
                paths: selected,
                known: state.world.folders().cloned().collect(),
                bases: bases(state, base),
            }),
            page: state.page,
        };
        Op::new(workspace, ask, false, Kind::InspectProject(Box::new(pending)))
    };
    state.ops.insert(id, op);
    Ok(())
}

fn known_checkout(state: &State, row: &Selected) -> bool {
    let contains = |dir: &Dir| dir.contains(&row.path) || dir.contains(&row.resolved);
    state.receipts.iter().any(|receipt| {
        contains(&receipt.ticket.path)
            || contains(&receipt.ticket.repo)
            || receipt
                .ticket
                .plan
                .as_ref()
                .is_some_and(|plan| contains(&plan.destination))
    }) || state.world.folders().any(|known| {
        (known.common.is_some() || known.git_identity.is_some())
            && (contains(&known.path)
                || known.identity.is_some() && known.identity == row.identity
                || known
                    .git_identity
                    .as_ref()
                    .is_some_and(|git| contains(&git.root)))
    })
}

pub(super) fn validate(
    state: &State,
    workspace: &WorkspaceId,
    pending: &Pending,
    facts: &Observations,
    changing: Option<&str>,
) -> Result<Vec<ProjectFolder>, Refusal> {
    let check = &pending.check;
    let (base, existing) = match &pending.action {
        Action::Create { base, .. } => (base.clone(), None),
        Action::Add { instance, .. } => {
            if !current(state, workspace, pending.page, instance)
                && !(changing.is_some() && super::roots::live_binding(state, workspace, instance))
            {
                return Err(Refusal::WorkspaceChanged);
            }
            (None, state.world.workspaces.get(workspace))
        }
    };
    if pending.page != state.page
        || state.world.folders().ne(&check.known)
        || bases(state, base) != check.bases
        || facts.bases.len() != check.bases.len()
        || facts.selected.iter().map(|row| &row.path).ne(&check.paths)
    {
        return Err(Refusal::WorkspaceChanged);
    }
    let mut keys = BTreeSet::new();
    let mut ids = BTreeSet::new();
    if let Some(ws) = existing {
        for folder in &ws.folders {
            ids.insert(folder.id.clone());
            if Some(folder.id.as_str()) != changing {
                keys.extend(facts.known_keys.get(&folder.path).copied());
            }
        }
    }
    let mut folders = Vec::new();
    for row in &facts.selected {
        let path = row.path.as_str().to_owned();
        if !keys.insert(row.key)
            || existing.is_some_and(|ws| {
                ws.folders.iter().any(|folder| {
                    Some(folder.id.as_str()) != changing
                        && (folder.path == row.path
                            || folder.path == row.resolved
                            || row.identity.is_some() && folder.identity == row.identity)
                })
            })
        {
            return Err(Refusal::DuplicateFolder { path });
        }
        // Git's registration can outlive a linked checkout's .git file.
        let registered = facts.linked.iter().any(|tree| tree.contains(&row.resolved));
        if row.linked || registered {
            return Err(Refusal::LinkedFolder { path });
        }
        if row.git.is_none() && (registered || known_checkout(state, row)) {
            return Err(Refusal::FolderUnavailable { path });
        }
        for at in [&row.path, &row.resolved] {
            if managed::reserved(state, at)
                || create::reserved(state, at)
                || state.ops.values().any(|op| {
                    create::holds_folder(op, |dir| dir.overlaps(at))
                        || op.scope().held_folders().any(|dir| dir.overlaps(at))
                })
                || facts.bases.iter().any(|base| at.contains(base))
            {
                return Err(Refusal::LocationHeld);
            }
        }
        if let Action::Add {
            resolved: Some(at), ..
        } = &pending.action
        {
            if at != &row.resolved {
                return Err(Refusal::FolderUnavailable { path });
            }
        }
        let id = row.id.clone();
        if id.is_empty() || !ids.insert(id.clone()) {
            return Err(Refusal::Busy);
        }
        folders.push(ProjectFolder {
            id,
            path: row.path.clone(),
            identity: row.identity.clone(),
            git_identity: row.git.clone(),
            session_origins: None,
            common: None,
        });
    }
    Ok(folders)
}

pub(super) fn inspection_refusal(error: InspectionError) -> Refusal {
    match error {
        InspectionError::Busy => Refusal::Busy,
        InspectionError::Unavailable(dir) => Refusal::FolderUnavailable {
            path: dir.as_str().to_owned(),
        },
    }
}

pub(super) fn observed(mut folder: ProjectFolder) -> ProjectFolder {
    folder.common = folder.git_identity.as_ref().map(|git| git.common.clone());
    folder
}

pub(super) fn inspected(state: &mut State, id: OpId, result: Inspection, fx: &mut Fx) {
    let Some(op) = state.ops.get(&id) else { return };
    let Kind::InspectProject(pending) = &op.kind else {
        return;
    };
    let checked = result
        .map_err(inspection_refusal)
        .and_then(|facts| validate(state, &op.workspace, pending, &facts, None));
    let op = state.ops.get_mut(&id).expect("checking project");
    let Kind::InspectProject(pending) = &op.kind else {
        return;
    };
    let folders = match checked {
        Ok(folders) => folders,
        Err(reason) => {
            answer_op(op, fx, Answer::refused(reason));
            return finish(state, id);
        }
    };
    match &pending.action {
        Action::Create { name, base } => {
            let (name, base) = (name.clone(), base.clone());
            reserve_workspace(&mut state.world, op, name, base, folders);
        }
        Action::Add { instance, .. } => {
            let ws = state
                .world
                .workspaces
                .get_mut(&op.workspace)
                .expect("held project");
            let expected = saved_folders(ws);
            let folder = folders.into_iter().next().expect("single selection");
            let cmd = Cmd::AddFolder {
                workspace: op.workspace.clone(),
                instance: Some(instance.clone()),
                expected,
                folder: Box::new(folder.clone()),
            };
            // Reserve the new path for the same cleanup checks as a creation.
            // Neither the other folders nor the teams change.
            ws.folders.push(observed(folder));
            op.kind = Kind::AddFolder;
            op.send(cmd);
        }
    }
}

fn reserve_workspace(
    world: &mut World,
    op: &mut Op,
    name: String,
    base: Option<Dir>,
    folders: Vec<ProjectFolder>,
) {
    let attached = folders.iter().cloned().map(observed).collect();
    let draft = WorkspaceDraft {
        name: name.clone(),
        worktree_base_dir: base.clone(),
        folders,
    };
    world.workspaces.insert(
        op.workspace.clone(),
        Workspace {
            name,
            mark: None,
            folders: attached,
            base,
            archived: false,
        },
    );
    op.kind = Kind::CreateWorkspace;
    op.send(Cmd::AddWorkspace {
        workspace: op.workspace.clone(),
        draft,
    });
}

pub(super) fn advance(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = state.ops.get_mut(&id).expect("pending project");
    let workspace = op.workspace.clone();
    let answer = match &op.sent[0].outcome {
        None => return,
        Some(Outcome::Rejected { why }) => {
            if matches!(
                op.kind,
                Kind::AddFolder
                    | Kind::EditFolders {
                        change: Some(_),
                        checked_page: Some(_)
                    }
            ) {
                state
                    .world
                    .workspaces
                    .get_mut(&workspace)
                    .expect("held project")
                    .folders
                    .pop();
            } else if matches!(op.kind, Kind::CreateWorkspace) {
                state.world.workspaces.remove(&workspace);
            }
            Answer::refused(Refusal::Rejected { why: why.clone() })
        }
        // An identical result found on reload before any grant cannot be
        // this operation's write. Refuse it instead of awaiting a receipt.
        Some(Outcome::Unchanged { .. })
            if matches!(
                op.kind,
                Kind::EditFolders {
                    checked_page: None,
                    ..
                }
            ) =>
        {
            Answer::refused(Refusal::WorkspaceChanged)
        }
        Some(Outcome::Applied { revision: Some(r) } | Outcome::Unchanged { revision: Some(r) }) => {
            if state.saved.is_none_or(|saved| saved < *r) {
                return;
            }
            if let Kind::EditFolders {
                change: Some(change),
                ..
            } = &op.kind
            {
                if change.plan.action != FolderChangeAction::Add {
                    let ws = state
                        .world
                        .workspaces
                        .get_mut(&workspace)
                        .expect("held project");
                    let mut selected = ws.folders.pop().expect("reserved candidate");
                    if let Cmd::ChangeFolder {
                        moved_teams: Some(teams),
                        ..
                    } = &op.sent[0].cmd
                    {
                        selected.id.clone_from(&change.plan.from.id);
                        for id in teams {
                            let team = state.world.teams.get_mut(id).expect("held team");
                            if let TeamAt::Attached { cwd, .. } = &mut team.at {
                                cwd.clone_from(&selected.path);
                            }
                        }
                    }
                    let old = ws
                        .folders
                        .iter_mut()
                        .find(|row| row.id == change.plan.from.id)
                        .expect("held binding");
                    *old = selected;
                }
            } else if let Cmd::DetachFolder { folder_id, .. } = &op.sent[0].cmd {
                // Keep the entire old list protected through save failure,
                // replacement and replay. No checkout or session is removed.
                let ws = state
                    .world
                    .workspaces
                    .get_mut(&workspace)
                    .expect("held project");
                ws.folders.retain(|folder| &folder.id != folder_id);
            }
            Answer::Accepted {
                op: id,
                minted: Minted {
                    workspace: matches!(op.kind, Kind::CreateWorkspace).then_some(workspace),
                    ..Minted::default()
                },
            }
        }
        Some(_) => return,
    };
    answer_op(op, fx, answer);
    finish(state, id);
}
