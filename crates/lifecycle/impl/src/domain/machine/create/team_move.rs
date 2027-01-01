//! A standing team moves its next starts to a worktree made for it. Its
//! row, its directory and the starts of its panes stay as they are until
//! the deck has saved the new target. An outcome nobody can prove is kept
//! on record and holds only the new place.
use super::{create_mut, durable, made_binding, place, work_create, Create, CreateStage};
use crate::domain::command::{Cmd, Outcome, TeamDestination};
use crate::domain::dir::Dir;
use crate::domain::doors::{CreateError, Created};
use crate::domain::ids::{AskId, OpId, TeamId, WorkspaceId};
use crate::domain::journal::{Entry, MoveStop, Ticket, Work};
use crate::domain::machine::queries::PreviousTeamTarget;
use crate::domain::machine::{answer_op, boot, finish, managed, queries, Effect, Event, Fx, Kind, Op, State, Warning};
use crate::domain::model::{Answer, Draft, Minted, Refusal, Site};
use crate::domain::world::{TeamAt, Workspace};
use keepdeck_fsm::Owed;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TeamMove {
    pub(super) create: Create,
    /// The target the team keeps unless the new one is saved.
    from: TeamDestination,
    stop: Option<MoveStop>,
    /// The new target is saved, or Git refused before making anything.
    done: bool,
}

/// What the deck holds for the team now.
enum Saved {
    /// The page did not report the whole binding.
    Unknown,
    Gone,
    At(TeamDestination),
}

fn saved_target(state: &State, workspace: &WorkspaceId, team: &TeamId) -> Saved {
    let Some(row) = state.world.teams.get(team).filter(|row| &row.workspace == workspace) else { return Saved::Gone };
    let TeamAt::Attached { cwd, branch } = &row.at else { return Saved::Gone };
    let fact = state.starts.facts.as_ref()
        .and_then(|facts| facts.workspaces.get(workspace)?.teams.get(team))
        .filter(|fact| &Dir::new(&fact.cwd) == cwd);
    match fact.and_then(|fact| fact.target.clone()) {
        Some(target) => Saved::At(TeamDestination { cwd: cwd.clone(), branch: branch.clone(), target }),
        None => Saved::Unknown,
    }
}

fn destination(ws: &Workspace, ticket: &Ticket) -> Option<TeamDestination> {
    let target = made_binding(ws, ticket)?;
    Some(TeamDestination { cwd: ticket.path.clone(), branch: Some(ticket.branch.clone()), target })
}

fn not_moved(path: &Dir) -> Answer {
    Answer::refused(Refusal::TeamNotMoved { path: path.as_str().to_owned() })
}

impl TeamMove {
    /// `shown`: the target the person saw before choosing the new one.
    pub(in crate::domain::machine) fn plan(
        state: &State, ask: AskId, workspace: WorkspaceId, team: TeamId, site: Site, shown: Option<Box<PreviousTeamTarget>>,
    ) -> Result<Op, Refusal> {
        let current = queries::previous_target(state, &workspace, &team)?;
        let Saved::At(from) = saved_target(state, &workspace, &team) else { return Err(Refusal::WorkspaceChanged) };
        if shown.as_deref() != Some(&current) || !matches!(&site, Site::New { source: Some(_), .. }) {
            return Err(Refusal::WorkspaceChanged);
        }
        let create = Create::new(team, Draft(serde_json::Value::Null), site, Vec::new(), None, false);
        create.check_source(state, &workspace)?;
        Ok(Op::new(workspace, ask, true, Kind::MoveTeam(Box::new(Self { create, from, stop: None, done: false }))))
    }

    /// The operation from its entry, and whether it waits for a later launch.
    /// The saved deck decides: no branch here asks Git to create again.
    pub(in crate::domain::machine) fn restore(
        state: &State, entry: &Entry, team: &TeamId, ticket: &Ticket, from: &TeamDestination, stop: Option<MoveStop>,
    ) -> (Self, bool) {
        let site = Site::New { place: None, base: ticket.base.clone(), source: None };
        let mut create = Create::new(team.clone(), Draft(serde_json::Value::Null), site, Vec::new(), None, false);
        create.stage = CreateStage::Settling;
        create.ticket = Some(ticket.clone());
        let mut change = Self { create, from: from.clone(), stop, done: false };
        if change.stopped() || !state.boot.cleans() {
            return (change, true);
        }
        let proven = boot::receipt_of(state, entry, team, ticket);
        let made = state.world.workspaces.get(&entry.workspace)
            .and_then(|ws| destination(ws, proven.as_ref().unwrap_or(ticket)));
        match saved_target(state, &entry.workspace, team) {
            Saved::Unknown => return (change, true),
            Saved::At(at) if Some(&at) == made.as_ref() => change.done = true,
            _ if state.usage.unknown() => return (change, true),
            Saved::At(at) if &at == from => match proven {
                Some(ticket) => {
                    change.create.ticket = Some(ticket);
                    change.create.stage = CreateStage::Verifying;
                }
                None => change.stop = Some(MoveStop::Unproven),
            },
            Saved::At(_) | Saved::Gone => change.stop = Some(MoveStop::TargetChanged),
        }
        (change, false)
    }

    pub(in crate::domain::machine) fn journaled(&self) -> Option<Work> {
        let ticket = self.create.ticket.clone().filter(|_| self.create.stage != CreateStage::Placing)?;
        Some(Work::MoveTeam { team: self.create.team.clone(), ticket, from: self.from.clone(), stop: self.stop })
    }

    pub(in crate::domain::machine) fn team(&self) -> &TeamId {
        &self.create.team
    }

    pub(in crate::domain::machine) fn roll_back(&mut self) {
        self.create.stage = CreateStage::RollingBack;
    }

    pub(in crate::domain::machine) fn rolling_back(&self) -> bool {
        self.create.stage == CreateStage::RollingBack
    }

    /// Why it did not finish is known: nothing resumes it by itself.
    fn stopped(&self) -> bool {
        self.stop.is_some() || self.create.uncertain()
    }

    pub(super) fn making(&self) -> Option<&Create> {
        (!self.done).then_some(&self.create)
    }

    /// Nothing starts in the new worktree before the deck has saved it.
    pub(in crate::domain::machine) fn places(&self) -> impl Iterator<Item = &Dir> {
        self.making().and_then(|create| create.ticket.as_ref()).into_iter()
            .flat_map(|ticket| std::iter::once(&ticket.path).chain(ticket.plan.iter().map(|plan| &plan.destination)))
    }

    /// The place asked about or already held meets `dir`.
    pub(in crate::domain::machine) fn meets(&self, dir: &Dir) -> bool {
        self.places().chain(self.create.probing.iter().map(|(path, _)| path)).any(|at| at.overlaps(dir))
    }
}

impl Op {
    /// A move that left its team where the deck has it. What remains of it
    /// concerns the new place only.
    pub(in crate::domain::machine) fn left_team(&self) -> bool {
        self.owed && matches!(&self.kind, Kind::MoveTeam(change) if change.done || change.stopped() || change.rolling_back())
    }
}

/// The team's next target is not settled yet.
pub(in crate::domain::machine) fn moving_team(state: &State, team: &TeamId) -> bool {
    state.ops.values().any(|op| matches!(&op.kind, Kind::MoveTeam(change) if change.team() == team) && !op.left_team())
}

/// Git answered, or an earlier answer was confirmed on disk.
pub(super) fn made(state: &mut State, id: OpId, result: Created, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    let workspace = op.workspace.clone();
    let Kind::MoveTeam(change) = &mut op.kind else { return };
    let ticket = change.create.ticket.as_mut().expect("a ticket");
    let path = ticket.path.clone();
    let answer = match result {
        Err(CreateError::Uncertain { issue, reason }) => {
            ticket.issue = Some(issue);
            fx.warn(Warning::CreationUncertain { op: id, path: path.clone(), reason });
            not_moved(&path)
        }
        Err(CreateError::Refused(reason)) => {
            change.done = true;
            fx.warn(Warning::WorktreeNotCreated { op: id, path: path.clone(), reason: reason.clone() });
            Answer::refused(Refusal::WorktreeNotCreated { path: path.as_str().to_owned(), reason })
        }
        Ok(_) => {
            let to = state.world.workspaces.get(&workspace).and_then(|ws| destination(ws, ticket));
            change.create.stage = CreateStage::Settling;
            if let Some(to) = to {
                let cmd = Cmd::MoveTeam { workspace, team: change.team().clone(), from: Box::new(change.from.clone()), to: Box::new(to) };
                op.send(cmd);
                return;
            }
            change.stop = Some(MoveStop::Unproven);
            not_moved(&path)
        }
    };
    answer_op(op, fx, answer);
}

/// The worktree found at the recorded place is not provably this attempt's.
pub(super) fn unproven(change: &mut TeamMove) {
    change.stop = Some(MoveStop::Unproven);
    change.create.stage = CreateStage::Settling;
}

pub(in crate::domain::machine) fn advance_move(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = &state.ops[&id];
    let Kind::MoveTeam(change) = &op.kind else { return };
    if change.done {
        return finish(state, id);
    }
    if change.stop.is_some() {
        // Free the team only once the reason is on disk: without it a later
        // launch could take the old target for an unfinished move.
        if durable(id, op, state.saved) {
            state.ops.get_mut(&id).expect("the move").owed = true;
        }
        return;
    }
    match change.create.stage {
        CreateStage::Placing => {
            if let Some(refusal) = place(state, id) {
                answer_op(state.ops.get_mut(&id).expect("the move"), fx, Answer::refused(refusal));
                state.ops.remove(&id);
            }
        }
        CreateStage::Journaling if durable(id, op, state.saved) => protect(state, id, CreateStage::Creating),
        CreateStage::Verifying if change.create.protected.is_none() => protect(state, id, CreateStage::Verifying),
        CreateStage::Settling => settle(state, id, fx),
        CreateStage::Journaling | CreateStage::Verifying | CreateStage::RollingBack | CreateStage::Adding | CreateStage::Creating => {}
    }
}

/// The team's present directory is protected with everyone else's: it is
/// not the one being made.
fn protect(state: &mut State, id: OpId, stage: CreateStage) {
    let protected = managed::protection(state, id, Default::default(), Default::default());
    let create = state.ops.get_mut(&id).and_then(create_mut).expect("the move");
    create.protected = Some(protected);
    create.stage = stage;
}

fn settle(state: &mut State, id: OpId, fx: &mut Fx) {
    let saved = state.saved;
    let op = state.ops.get_mut(&id).expect("the move");
    let Kind::MoveTeam(change) = &mut op.kind else { return };
    let Some(sent) = op.sent.last() else { return };
    let (Cmd::MoveTeam { to, .. }, Some(outcome)) = (&sent.cmd, &sent.outcome) else { return };
    let ticket = change.create.ticket.as_ref().expect("a ticket");
    if matches!(outcome, Outcome::Rejected { .. }) {
        let answer = not_moved(&ticket.path);
        change.stop = Some(MoveStop::TargetChanged);
        return answer_op(op, fx, answer);
    }
    if outcome.revision().is_none() || !sent.settled(saved) {
        return;
    }
    let team = state.world.teams.get_mut(change.team()).expect("a held team");
    team.at = TeamAt::Attached { cwd: to.cwd.clone(), branch: to.branch.clone() };
    team.common = ticket.plan.as_ref().map(|plan| plan.common.clone());
    change.done = true;
    answer_op(op, fx, Answer::Accepted { op: id, minted: Minted::default() });
    finish(state, id);
}

pub(in crate::domain::machine) fn work_move(state: &State, id: OpId, op: &Op, change: &TeamMove, owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    work_create(state, id, op, &change.create, owed)
}
