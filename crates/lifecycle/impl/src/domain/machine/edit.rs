//! A project edit owns the interval between deciding all fields together
//! and the deck confirming that exact write on disk.
use super::{answer_op, create, finish, Fx, Kind, State};
use crate::domain::command::{Cmd, Outcome};
use crate::domain::dir::Dir;
use crate::domain::ids::{OpId, ProjectId};
use crate::domain::model::{Answer, Intent, Landing, Minted, Refusal, ProjectPatch, ProjectSettings};

/// Only operations that consume the settings or replace the project
/// have to wait. In particular a Stop needs no project settings.
pub(super) fn blocks(state: &State, intent: &Intent) -> bool {
    let settings = matches!(intent, Intent::AddFolder { .. } | Intent::ChangeFolder { .. } | Intent::DetachFolder { .. }
        | Intent::EditProject { .. } | Intent::ChangeTeamTarget { .. } | Intent::CreateTeam { .. }
        | Intent::Continue { landing: Landing::NewTeam { .. }, .. }
        | Intent::CloseProject { .. } | Intent::Archive { .. } | Intent::RemoveUnheld { .. });
    // Detach also holds the bindings checked against the session index.
    let bindings = matches!(intent, Intent::Continue { .. } | Intent::Retry { .. } | Intent::Seat { .. }
        | Intent::Relocate { .. } | Intent::StartFresh { .. } | Intent::CloseAgent { .. } | Intent::Disband { .. });
    settings && state.ops.values().any(|op| &op.project == intent.project()
        && (matches!(op.kind, Kind::EditProject | Kind::InspectProject(_) | Kind::AddFolder)
            || op.kind.target_selection().is_some_and(|(choice, _)| choice.request.attaching())))
        || (settings || bindings) && super::project::detaching(state, intent.project())
}

pub(super) fn plan(
    state: &State, project: &ProjectId, page: u64, instance: &str,
    expected: &ProjectSettings, patch: ProjectPatch,
) -> Result<ProjectSettings, Refusal> {
    let project_record = &state.world.projects[project];
    let fact = state.starts.facts.as_ref().and_then(|facts| facts.projects.get(project));
    if page != state.page || page != state.facts_page || instance.is_empty()
        || !fact.is_some_and(|fact| fact.instance == instance)
        || project_record.name != expected.name || project_record.mark != expected.mark
        || project_record.base != expected.worktree_base_dir.as_deref().map(Dir::new)
    {
        return Err(Refusal::ProjectChanged);
    }
    let mut target = expected.clone();
    if let Some(name) = patch.name {
        let name = name.trim();
        if name.is_empty() {
            return Err(Refusal::ProjectNameRequired);
        }
        target.name = name.to_owned();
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
    if state.ops.values().any(|op| &op.project == project && (
        create::create_of(op).is_some() && !op.left_team() || matches!(op.kind, Kind::ChangeTeamTarget(_) | Kind::RemoveUnheld(_) | Kind::ManageWorktree(_))
        || (matches!(op.kind, Kind::CreateProject) && op.ask.is_some())
    )) {
        return Err(Refusal::Busy);
    }
    Ok(target)
}

pub(super) fn advance(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = state.ops.get_mut(&id).expect("pending edit");
    let Kind::EditProject = &op.kind else { return };
    let sent = &op.sent[0];
    let Cmd::ApplyProjectEdit { target, .. } = &sent.cmd else { return };
    let answer = match &sent.outcome {
        None => return,
        Some(Outcome::Rejected { why }) => Answer::refused(Refusal::Rejected { why: why.clone() }),
        Some(Outcome::Applied { revision: Some(r) } | Outcome::Unchanged { revision: Some(r) }) => {
            if state.saved.is_none_or(|saved| saved < *r) {
                return;
            }
            let project_record = state.world.projects.get_mut(&op.project).expect("held project");
            project_record.name.clone_from(&target.name);
            project_record.mark.clone_from(&target.mark);
            project_record.base = target.worktree_base_dir.as_deref().map(Dir::new);
            Answer::Accepted { op: id, minted: Minted::default() }
        }
        Some(_) => Answer::refused(Refusal::ProjectChanged),
    };
    answer_op(op, fx, answer);
    finish(state, id);
}
