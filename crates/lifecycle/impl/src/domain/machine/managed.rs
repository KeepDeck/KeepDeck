//! A standalone checkout has no team. Its single journaled Git step is
//! never repeated on boot.
use super::{capture, create, finish, snapshot::Reading, Effect, Event, Fx, Kind, Op, State, Warning};
use crate::domain::{
    command::Cmd,
    dir::Dir,
    ids::{AskId, OpId, PaneId, TeamId},
    model::{Answer, Refusal, Site},
    world::ProjectFolder,
};
use keepdeck_fsm::Owed;
use keepdeck_lifecycle_api::worktree::{Action, Failure, Request, Status, StepResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub request: Box<Request>,
    pub space: Dir,
    pub recovering: bool,
    pub rolling_back: bool,
    // Snapshot once. Changing a published effect would ask the runtime
    // to start a second worker while the first is still holding the lock.
    protected: Option<Vec<Dir>>,
    pub result: Option<StepResult>,
}

impl Job {
    pub fn new(request: Box<Request>, space: Dir, recovering: bool) -> Box<Self> {
        Box::new(Self {
            request,
            space,
            recovering,
            rolling_back: false,
            protected: None,
            result: None,
        })
    }

    pub fn destination(&self) -> Option<Dir> {
        match &self.request.ticket.action {
            Action::Move { path, .. } => Some(Dir::new(path)),
            _ => None,
        }
    }

    pub(super) fn dispatched(&self) -> bool {
        self.protected.is_some() && self.result.is_none() && !self.recovering
    }

    fn covers(&self, path: &Dir) -> bool {
        Dir::new(&self.request.ticket.path).overlaps(path)
            || self.destination().is_some_and(|dest| dest.overlaps(path))
    }
}

pub(super) fn job(op: &Op) -> Option<&Job> {
    match &op.kind {
        Kind::ManageWorktree(job) => Some(job),
        _ => None,
    }
}

pub(super) fn reserved(state: &State, path: &Dir) -> bool {
    state
        .ops
        .values()
        .filter_map(job)
        .any(|job| job.covers(path))
        || state.writers.values().flat_map(|w| w.nested_dirs()).any(|child| child.overlaps(path))
}

pub(super) fn writing(state: &State, source: Option<&ProjectFolder>) -> bool {
    state.ops.values().filter_map(job).any(|job| source.is_none_or(|folder| folder.branch_space() == &job.space))
}

fn current<'a>(state: &'a State, request: &Request) -> Option<&'a ProjectFolder> {
    let project_record = state.live_roots().0.get(&request.project)?;
    let root = project_record.git_directory(request.team.as_ref(), request.folder_id.as_deref())?;
    if root.generation != request.generation || !state.boot.cleans() || state.usage.unknown()
        || state.sessions_down || capture::project_refusal(&Reading::live(state), &request.project).is_some()
    {
        return None;
    }
    create::write_source(state, &request.project, request.team.as_ref(), &Dir::new(&root.cwd), request.ticket.repo_link.as_ref()).ok()?
}

// Includes other projects and work in flight. The native door checks
// the same set after resolving filesystem aliases outside the pure machine.
pub(super) fn protected(state: &State, except: Option<OpId>) -> BTreeSet<Dir> {
    holding(state, except, &BTreeSet::new(), &BTreeSet::new())
}

pub(super) fn holding(state: &State, except: Option<OpId>, leaving: &BTreeSet<TeamId>, panes: &BTreeSet<PaneId>) -> BTreeSet<Dir> {
    let mut dirs: BTreeSet<_> = state.world.folders().map(|folder| folder.path.clone()).collect();
    dirs.extend(super::teardown::recorded_starts(state, except).cloned());
    dirs.extend(state.world.panes.iter().filter(|(id, _)| !panes.contains(id)).filter_map(|(_, row)| row.start.clone()));
    dirs.extend(state.world.teams.iter().filter(|(id, _)| !leaving.contains(id)).filter_map(|(_, row)| row.at.folder()).cloned());
    dirs.extend(state.writers.values().flat_map(|w| w.nested_dirs()).cloned());
    dirs.extend(state.sessions.open().values().filter_map(|s| s.dir.clone()));
    dirs.extend(state.attempts.values().filter_map(|a| a.dir.clone()));
    dirs.extend(
        state
            .permits
            .values()
            .chain(state.writers.values())
            .filter_map(|w| w.dir.clone()),
    );
    for (id, op) in &state.ops {
        if Some(*id) == except {
            continue;
        }
        dirs.extend(op.scope().held_folders());
        if let Some(creation) = create::create_of(op).filter(|c| except.is_none() || c.taken_by != except) {
            if let Some(Site::Checked { checked, .. }) = &creation.site {
                dirs.insert(checked.cwd.clone());
                dirs.insert(checked.resolved.clone());
            }
            if let Some(Site::Existing { cwd }) = &creation.site {
                dirs.insert(cwd.clone());
            }
            if let Some((path, _)) = &creation.probing {
                dirs.insert(path.clone());
            }
            if let Some(ticket) = &creation.ticket {
                dirs.insert(ticket.path.clone());
                dirs.extend(ticket.plan.iter().map(|plan| plan.destination.clone()));
            }
        }
        if let Some(t) = op.teardown() {
            dirs.extend(t.removals.iter().map(|r| r.path.clone()));
        }
    }
    dirs
}

pub(super) fn protection(
    state: &State,
    id: OpId,
    leaving: BTreeSet<TeamId>,
    panes: BTreeSet<PaneId>,
) -> crate::domain::doors::Protection {
    projects(state, holding(state, Some(id), &leaving, &panes).into_iter().collect())
}

pub(super) fn projects(state: &State, paths: Vec<Dir>) -> crate::domain::doors::Protection {
    let roots = &state.world.projects;
    crate::domain::doors::Protection {
        paths,
        bases: roots.values().filter_map(|project_record| project_record.base.clone()).collect(),
        repositories: state.world.folders().filter(|folder| folder.common.is_some()).map(|folder| folder.path.clone()).collect(),
    }
}

pub(super) fn capture(state: &mut State, ask: AskId, request: Box<Request>, fx: &mut Fx) {
    if super::project::detaching(state, &request.project) {
        return fx.answer(ask, Answer::refused(Refusal::Busy));
    }
    let Some(source) = current(state, &request) else {
        return fx.answer(ask, Answer::refused(Refusal::TargetLeaving));
    };
    let project = request.project.clone();
    let held = create::held_except(state, Some(source), None);
    if held.reading && request.ticket.branch.is_some() {
        return fx.answer(ask, Answer::refused(Refusal::Busy));
    }
    if request
        .ticket
        .branch
        .as_ref()
        .is_some_and(|name| held.holds_branch(name))
    {
        return fx.answer(ask, Answer::refused(Refusal::LocationHeld));
    }
    let space = source.branch_space().clone();
    let managed = Job::new(request, space, false);
    if writing(state, Some(source))
        || state.writers.values().any(|w| create::spaces_overlap(source.common.as_ref(), w.space.as_ref()))
        || protected(state, None)
            .iter()
            .any(|path| managed.covers(path))
    {
        return fx.answer(ask, Answer::refused(Refusal::Busy));
    }
    let id = state.mint_op();
    state.ops.insert(
        id,
        Op::new(project, ask, true, Kind::ManageWorktree(managed)),
    );
}

pub(super) fn advance(state: &mut State, id: OpId) {
    let op = &state.ops[&id];
    let job = job(op).expect("standalone ticket");
    // A restart with a pending notice resumes delivery of that observation.
    // A later filesystem change must not replace the result already recorded.
    if job.result.is_some() || op.sent.iter().any(|sent| matches!(sent.cmd, Cmd::WorktreeRecovery { .. })) {
        if op.all_settled(state.saved) {
            finish(state, id);
        }
        return;
    }
    if job.protected.is_some() || !super::durable(id, op, state.saved) {
        return;
    }
    let paths = protected(state, Some(id));
    let stale = !job.recovering
        && (current(state, &job.request).is_none_or(|folder| folder.branch_space() != &job.space)
            || paths.iter().any(|d| job.covers(d)));
    let Kind::ManageWorktree(job) = &mut state.ops.get_mut(&id).expect("operation").kind else {
        return;
    };
    if stale {
        job.result = Some(Err(Failure::Stale));
    } else {
        job.protected = Some(paths.into_iter().collect());
    }
}

pub(super) fn work(id: OpId, job: &Job, owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    match &job.protected {
        Some(dirs) if job.result.is_none() => owed.run(Effect::ManageWorktree {
            op: id,
            request: job.request.clone(),
            recovering: job.recovering,
            protected: dirs.clone(),
        }),
        _ => owed,
    }
}

pub(super) fn done(state: &mut State, id: OpId, result: StepResult, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    let Kind::ManageWorktree(job) = &mut op.kind else { return };
    if job.protected.is_none() || job.result.is_some() {
        return;
    }
    job.result = Some(result);
    if job.recovering && result != Ok(Status::Completed) {
        let path = Dir::new(&job.request.ticket.path);
        fx.warn(Warning::WorktreeRecovery { op: id, path: path.clone(), result });
        op.send(Cmd::WorktreeRecovery {
            project: op.project.clone(),
            path,
            partial: result == Ok(Status::Partial),
        });
    }
}
