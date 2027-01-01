//! A workspace edit owns the interval between deciding all fields together
//! and the deck confirming that exact write on disk.
use super::{answer_op, create, finish, Fx, Kind, State};
use crate::domain::command::{Cmd, Outcome};
use crate::domain::dir::Dir;
use crate::domain::ids::{OpId, WorkspaceId};
use crate::domain::model::{Answer, Intent, Landing, Minted, Refusal, WorkspacePatch, WorkspaceSettings};

/// Only operations that consume the settings or replace the workspace
/// have to wait. In particular a Stop needs no workspace settings.
pub(super) fn blocks(state: &State, intent: &Intent) -> bool {
    let settings = matches!(intent, Intent::AddFolder { .. } | Intent::ChangeFolder { .. } | Intent::DetachFolder { .. }
        | Intent::EditWorkspace { .. } | Intent::ChangeTeamTarget { .. } | Intent::CreateTeam { .. }
        | Intent::Continue { landing: Landing::NewTeam { .. }, .. }
        | Intent::CloseWorkspace { .. } | Intent::Archive { .. } | Intent::RemoveUnheld { .. });
    // Detach also holds the bindings checked against the session index.
    let bindings = matches!(intent, Intent::Continue { .. } | Intent::Retry { .. } | Intent::Seat { .. }
        | Intent::Relocate { .. } | Intent::StartFresh { .. } | Intent::CloseAgent { .. } | Intent::Disband { .. });
    settings && state.ops.values().any(|op| &op.workspace == intent.workspace()
        && matches!(op.kind, Kind::EditWorkspace | Kind::InspectProject(_) | Kind::AddFolder))
        || (settings || bindings) && super::project::detaching(state, intent.workspace())
}

fn absolute(path: &str) -> bool {
    path.starts_with('/') || path.starts_with(r"\\")
        || matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

pub(super) fn plan(
    state: &State, workspace: &WorkspaceId, page: u64, instance: &str,
    expected: &WorkspaceSettings, patch: WorkspacePatch,
) -> Result<WorkspaceSettings, Refusal> {
    let ws = &state.world.workspaces[workspace];
    let fact = state.starts.facts.as_ref().and_then(|facts| facts.workspaces.get(workspace));
    if page != state.page || page != state.facts_page || instance.is_empty()
        || !fact.is_some_and(|fact| fact.instance == instance && fact.cwd == expected.cwd)
        || ws.name != expected.name || ws.mark != expected.mark || ws.primary.path != Dir::new(&expected.cwd)
        || ws.base != expected.worktree_base_dir.as_deref().map(Dir::new)
    {
        return Err(Refusal::WorkspaceChanged);
    }
    let mut target = expected.clone();
    if let Some(cwd) = patch.cwd {
        let cwd = cwd.trim();
        let dir = Dir::new(cwd);
        if dir != ws.primary.path {
            if cwd.is_empty() {
                return Err(Refusal::BlankCwd);
            }
            if !absolute(cwd) {
                return Err(Refusal::RelativeCwd);
            }
            // A settings patch cannot replace a folder, even when only
            // a closed conversation remembers the original directory.
            return Err(Refusal::CwdNotEmpty {
                teams: state.world.teams_of(workspace).len(),
                panes: state.world.panes_of(workspace).len(),
            });
        }
    }
    if let Some(name) = patch.name {
        let name = name.trim();
        target.name = if name.is_empty() {
            let cwd = Dir::new(&target.cwd);
            cwd.as_str().rsplit('/').next().filter(|part| !part.is_empty()).unwrap_or("Workspace").to_owned()
        } else {
            name.to_owned()
        };
    }
    if let Some(mark) = patch.mark {
        let mark = mark.trim();
        if mark.chars().count() > 2 {
            return Err(Refusal::MarkTooLong);
        }
        target.mark = (!mark.is_empty()).then(|| mark.to_owned());
    }
    if let Some(base) = patch.worktree_base_dir {
        let base = base.trim();
        target.worktree_base_dir = (!base.is_empty()).then(|| base.to_owned());
    }
    if state.ops.values().any(|op| &op.workspace == workspace && (
        create::create_of(op).is_some() && !op.left_team() || matches!(op.kind, Kind::ChangeTeamTarget(_) | Kind::RemoveUnheld(_) | Kind::ManageWorktree(_))
        || (matches!(op.kind, Kind::CreateWorkspace) && op.ask.is_some())
    )) {
        return Err(Refusal::Busy);
    }
    Ok(target)
}

pub(super) fn advance(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = state.ops.get_mut(&id).expect("pending edit");
    let Kind::EditWorkspace = &op.kind else { return };
    let sent = &op.sent[0];
    let Cmd::ApplyWorkspaceEdit { target, .. } = &sent.cmd else { return };
    let answer = match &sent.outcome {
        None => return,
        Some(Outcome::Rejected { why }) => Answer::refused(Refusal::Rejected { why: why.clone() }),
        Some(Outcome::Applied { revision: Some(r) } | Outcome::Unchanged { revision: Some(r) }) => {
            if state.saved.is_none_or(|saved| saved < *r) {
                return;
            }
            let ws = state.world.workspaces.get_mut(&op.workspace).expect("held workspace");
            ws.name.clone_from(&target.name);
            ws.mark.clone_from(&target.mark);
            ws.base = target.worktree_base_dir.as_deref().map(Dir::new);
            Answer::Accepted { op: id, minted: Minted::default() }
        }
        Some(_) => Answer::refused(Refusal::WorkspaceChanged),
    };
    answer_op(op, fx, answer);
    finish(state, id);
}
