//! A project is one deck write. Check the entire selection before exposing
//! any folder, then hold every folder until the page confirms its revision.
use super::{answer_op, create, finish, managed, Fx, Kind, State};
use crate::domain::command::{Cmd, Outcome, WorkspaceDraft};
use crate::domain::dir::Dir;
use crate::domain::doors::{FolderCheck, Inspection, InspectionError, Observations, Selected};
use crate::domain::ids::{OpId, WorkspaceId};
use crate::domain::model::{Answer, Minted, Refusal};
use crate::domain::world::{ProjectFolder, Workspace};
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
        legacy: bool,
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

fn bases(state: &State, base: Option<Dir>, legacy: bool) -> Vec<Dir> {
    // Older single-folder clients also allow a base inside their checkout.
    if legacy {
        return vec![];
    }
    state
        .world
        .workspaces
        .values()
        .filter_map(|ws| ws.base.clone())
        .chain(base)
        .collect()
}

fn selection(paths: Vec<String>, legacy: bool) -> Result<Vec<Dir>, Refusal> {
    if paths.is_empty() || paths.iter().any(|path| path.trim().is_empty()) {
        return Err(Refusal::BlankCwd);
    }
    let mut selected = Vec::new();
    for path in paths {
        let dir = Dir::new(&path);
        if !dir.as_str().starts_with('/') {
            return Err(Refusal::RelativeCwd);
        }
        // Never open a neighbouring directory by trimming its name.
        if !legacy && dir.as_str().trim_end_matches('/') != path.trim_end_matches('/') {
            return Err(Refusal::FolderUnavailable { path });
        }
        selected.push(dir);
    }
    Ok(selected)
}

fn current(state: &State, workspace: &WorkspaceId, page: u64, instance: &str) -> bool {
    // Live roots already confirm this page's first folder, assignment and path.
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
        paths: selection(vec![path], false)?,
        known: state.world.folders().cloned().collect(),
        bases: bases(state, None, false),
    });
    Ok(Box::new(Pending {
        action: Action::Add { instance, resolved },
        page,
        check,
    }))
}

pub(super) fn plan(
    state: &State,
    name: String,
    cwd: Option<String>,
    folders: Option<Vec<String>>,
    base: Option<Dir>,
) -> Result<Box<Pending>, Refusal> {
    let legacy = folders.is_none();
    let paths = folders.unwrap_or_else(|| cwd.into_iter().collect());
    let selected = selection(paths, legacy)?;
    let name = match name.trim() {
        "" if legacy => selected[0]
            .as_str()
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("Workspace"),
        "" => return Err(Refusal::ProjectNameRequired),
        name => name,
    }
    .to_owned();
    let base = base.filter(|dir| !dir.as_str().is_empty());
    let check = Box::new(FolderCheck {
        paths: selected,
        known: state.world.folders().cloned().collect(),
        bases: bases(state, base.clone(), legacy),
    });
    Ok(Box::new(Pending {
        action: Action::Create { name, legacy, base },
        check,
        page: state.page,
    }))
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

fn validate(
    state: &State,
    workspace: &WorkspaceId,
    pending: &Pending,
    facts: Observations,
) -> Result<Vec<ProjectFolder>, Refusal> {
    let check = &pending.check;
    let (base, legacy, existing) = match &pending.action {
        Action::Create { base, legacy, .. } => (base.clone(), *legacy, None),
        Action::Add { instance, .. } => {
            if !current(state, workspace, pending.page, instance) {
                return Err(Refusal::WorkspaceChanged);
            }
            (None, false, state.world.workspaces.get(workspace))
        }
    };
    if pending.page != state.page
        || state.world.folders().ne(&check.known)
        || bases(state, base, legacy) != check.bases
        || facts.bases.len() != check.bases.len()
        || facts.selected.iter().map(|row| &row.path).ne(&check.paths)
    {
        return Err(Refusal::WorkspaceChanged);
    }
    let mut keys = BTreeSet::new();
    let mut ids = BTreeSet::new();
    if let Some(ws) = existing {
        for folder in ws.folders() {
            ids.insert(folder.id.clone());
            keys.extend(facts.known_keys.get(&folder.path).copied());
        }
    }
    let mut folders = Vec::new();
    for row in facts.selected {
        let path = row.path.as_str().to_owned();
        if !keys.insert(row.key)
            || existing.is_some_and(|ws| {
                ws.folders().any(|folder| {
                    folder.path == row.path
                        || folder.path == row.resolved
                        || row.identity.is_some() && folder.identity == row.identity
                })
            })
        {
            return Err(Refusal::DuplicateFolder { path });
        }
        // Git's registration can outlive a linked checkout's .git file.
        let registered = facts.linked.iter().any(|tree| tree.contains(&row.resolved));
        if !legacy && (row.linked || registered) {
            return Err(Refusal::LinkedFolder { path });
        }
        if row.git.is_none() && (registered || known_checkout(state, &row)) {
            return Err(Refusal::FolderUnavailable { path });
        }
        for at in [&row.path, &row.resolved] {
            if managed::reserved(state, at)
                || create::reserved(state, at)
                || state.ops.values().any(|op| {
                    create::holds_folder(op, |dir| dir.overlaps(at))
                        || op.scope().folders.iter().any(|dir| dir.overlaps(at))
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
        let id = if legacy {
            ProjectFolder::LEGACY_ID.to_owned()
        } else {
            row.id
        };
        if id.is_empty() || !ids.insert(id.clone()) {
            return Err(Refusal::Busy);
        }
        folders.push(ProjectFolder {
            id,
            path: row.path,
            identity: row.identity,
            git_identity: row.git,
            common: None,
        });
    }
    Ok(folders)
}

pub(super) fn inspected(state: &mut State, id: OpId, result: Inspection, fx: &mut Fx) {
    let Some(op) = state.ops.get(&id) else { return };
    let Kind::InspectProject(pending) = &op.kind else {
        return;
    };
    let checked = result
        .map_err(|error| match error {
            InspectionError::Busy => Refusal::Busy,
            InspectionError::Unavailable(dir) => Refusal::FolderUnavailable {
                path: dir.as_str().to_owned(),
            },
        })
        .and_then(|facts| validate(state, &op.workspace, pending, facts));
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
    let mut rows = folders.iter().cloned().map(|mut folder| {
        folder.common = folder.git_identity.as_ref().map(|git| git.common.clone());
        folder
    });
    let (name, base) = match &pending.action {
        Action::Create { name, base, .. } => (name, base),
        Action::Add { instance, .. } => {
            let ws = state
                .world
                .workspaces
                .get_mut(&op.workspace)
                .expect("held project");
            let expected = ws
                .folders()
                .cloned()
                .map(|mut row| {
                    // Current Git discovery is host-only, independent of the saved binding.
                    row.common = None;
                    row
                })
                .collect();
            let cmd = Cmd::AddFolder {
                workspace: op.workspace.clone(),
                instance: Some(instance.clone()),
                expected,
                folder: Box::new(folders[0].clone()),
            };
            // Reserve the new path for the same cleanup checks as a creation.
            // Neither the primary folder nor the teams change.
            ws.additional.push(rows.next().expect("single selection"));
            op.kind = Kind::AddFolder;
            op.send(cmd);
            return;
        }
    };
    let primary = rows.next().expect("nonempty selection");
    let additional = rows.collect();
    let draft = WorkspaceDraft {
        name: name.clone(),
        cwd: primary.path.clone(),
        worktree_base_dir: base.clone(),
        folders: Some(folders),
    };
    state.world.workspaces.insert(
        op.workspace.clone(),
        Workspace {
            name: name.clone(),
            mark: None,
            primary,
            additional,
            base: base.clone(),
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
            if matches!(op.kind, Kind::AddFolder) {
                state
                    .world
                    .workspaces
                    .get_mut(&workspace)
                    .expect("held project")
                    .additional
                    .pop();
            } else {
                state.world.workspaces.remove(&workspace);
            }
            Answer::refused(Refusal::Rejected { why: why.clone() })
        }
        Some(Outcome::Applied { revision: Some(r) } | Outcome::Unchanged { revision: Some(r) }) => {
            if state.saved.is_none_or(|saved| saved < *r) {
                return;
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
