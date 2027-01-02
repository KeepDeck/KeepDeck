//! The one core of every teardown — close an agent, disband a team, close a
//! workspace, archive, restart, suspend. What differs is the operation's own
//! strategy; the steps are the same:
//!
//! queued behind the additive operations begun before it → its entry on disk
//! with the final membership → «forgotten» and «retire» → the deck's rows and
//! the sessions' stops, the admitted launches cancelled at the start boundary
//! → the plan for each folder, on disk before its first step → the steps →
//! the entry removed, or kept as a debt the next launch retries.

pub(super) mod plan;

use super::boundary::Boundary;
use super::launch::{LaunchOwner, Session};
use super::snapshot::{CloseFailure, TeamPhase};
use super::{answer_op, capture, durable, finish, Clean, Effect, Event, Fx, Kind, Op, State, Timer, Warning};
use super::{LEASE_WAIT, RETIRE_WAIT};
use crate::domain::command::{Cmd, Outcome};
use crate::domain::dir::Dir;
use crate::domain::doors::{CleanError, Protection};
use crate::domain::ids::{AskId, OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::journal::{CloseGitFailure, CloseGitReason, CloseProgress, Removal, Step, Target, Work};
use crate::domain::model::{self, Answer, CloseAction, Consent, Forget, Minted, RestartMode, Rows};
use crate::domain::world::{ProjectFolder, Workspace, World};
use keepdeck_fsm::Owed;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TearPhase {
    /// Waiting for the additive operations begun before it to end.
    Queued,
    /// Its entry is being written; the capture is provisional.
    Journaling,
    /// The first write failed: its entry is being taken back.
    RollingBack,
    /// «Retire» is out to the launch state: the secrets end before the process.
    Retiring,
    /// The deck's rows are going and the sessions are being stopped.
    Stopping,
    /// The branches born in each folder are being read for the plan.
    Reading,
    Cleaning,
    /// A Close took it over: it stops where it is.
    Abandoned,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waited {
    pub retire: bool,
    pub leases: bool,
}

/// The plan is rebuilt from the journal once. Its order never changes,
/// and each Git step refers to its own removal throughout a retry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Planned {
    step: Step,
    removal: Option<usize>,
    unverified: bool,
    status: StepStatus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum StepStatus {
    Due,
    Running(Arc<Protection>),
    AfterCheckout,
    Refused,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Teardown {
    pub kind: model::Teardown,
    pub target: Target,
    /// The teams it ends — none for a single pane's close, a restart, a suspend.
    pub teams: Vec<TeamId>,
    pub panes: Vec<PaneId>,
    pub consent: Consent,
    pub joined: Vec<OpId>,
    pub phase: TearPhase,
    pub removals: Vec<Removal>,
    #[serde(default)]
    pub(super) progress: CloseProgress,
    #[serde(default)]
    resolving: Option<CloseAction>,
    /// A recovered plan whose ownership did not check out at boot.
    #[serde(default)]
    pub(super) unverified: Vec<bool>,
    /// The folders whose plan is still being read.
    pub reading: BTreeSet<Dir>,
    plan: Vec<Option<Planned>>,
    pub done: Vec<Step>,
    /// Project Git failures live in progress so they survive a relaunch.
    pub failed: Vec<Step>,
    /// What the branch names it holds are unique within: its workspace's
    /// repository, taken while the workspace's row stands and journaled with
    /// them — its reservations outlive that row.
    pub space: Option<Dir>,
    /// Admitted launches it took over to the start boundary.
    pub boundary: Boundary,
    pub waited: Waited,
    /// Restored from the journal at boot: no session of a past launch is
    /// waited for.
    pub restored: bool,
    /// How a restart brings the pane back.
    #[serde(default)]
    pub restart_mode: RestartMode,
    #[serde(default)]
    pub restart_target: Option<super::start::RestartTarget>,
    #[serde(default)]
    pub stop_instance: Option<String>,
    #[serde(default)]
    pub assignment: Option<model::Assignment>,
    #[serde(default)]
    pub assignment_uuid: Option<String>,
    /// A suspend the machine made of a pane whose wake failed: put back down
    /// as it was, its start's hold kept.
    #[serde(default)]
    pub put_back: bool,
}

impl Teardown {
    pub fn new(kind: model::Teardown, target: Target, teams: Vec<TeamId>, panes: Vec<PaneId>, consent: Consent) -> Teardown {
        Teardown {
            kind,
            target,
            teams,
            panes,
            consent,
            joined: Vec::new(),
            phase: TearPhase::Queued,
            removals: Vec::new(),
            progress: CloseProgress::default(),
            resolving: None,
            unverified: Vec::new(),
            reading: BTreeSet::new(),
            plan: Vec::new(),
            done: Vec::new(),
            failed: Vec::new(),
            space: None,
            boundary: Boundary::default(),
            waited: Waited::default(),
            restored: false,
            restart_mode: RestartMode::default(),
            restart_target: None,
            stop_instance: None,
            assignment: None,
            assignment_uuid: None,
            put_back: false,
        }
    }

    /// A restart or a suspend of one pane.
    pub fn of_pane(kind: model::Teardown, pane: PaneId) -> Teardown {
        Teardown::new(kind, Target::Agent { pane }, Vec::new(), vec![pane], Consent::default())
    }

    pub(super) fn only_git_failed(&self) -> bool {
        self.kind == model::Teardown::Disband && !self.failed.is_empty()
            && self.failed.iter().all(|step| matches!(step, Step::Checkout { .. } | Step::Branch { .. }))
    }

    pub fn whole_workspace(&self) -> bool {
        matches!(self.kind, model::Teardown::CloseWorkspace | model::Teardown::Archive)
    }

    pub fn is_close(&self) -> bool {
        matches!(self.kind, model::Teardown::CloseAgent | model::Teardown::Disband | model::Teardown::CloseWorkspace)
    }

    /// Whether it ends a fork waiting to be bound on one of its panes: a
    /// teardown that takes the pane down does, and waits for that end; a
    /// restart brings the pane back up, and its relaunch is the binding.
    pub fn ends_forks(&self) -> bool {
        self.kind != model::Teardown::Restart
    }

    fn strategy(&self) -> model::Strategy {
        self.kind.strategy()
    }

    /// Who it ends, as the world says now. A team's members and a
    /// workspace's everything are read again when the queue lets it go, so
    /// the membership is the one the additive operations before it left.
    pub fn capture(&mut self, world: &World, workspace: &WorkspaceId) {
        if let Some(row) = world.workspaces.get(workspace) {
            if self.kind == model::Teardown::CloseWorkspace {
                self.progress.name = Some(row.name.clone());
            }
            // Only when it is the same for every folder: a checkout can
            // belong to any of them.
            let mut spaces = row.folders.iter().map(|folder| &folder.common);
            self.space = spaces.next().filter(|first| spaces.all(|other| other == *first)).cloned().flatten();
        }
        match self.kind {
            model::Teardown::CloseWorkspace | model::Teardown::Archive => {
                self.teams = world.teams_of(workspace);
                self.panes = world.panes_of(workspace);
            }
            model::Teardown::Disband => {
                self.panes = self.teams.iter().flat_map(|team| world.members(team)).collect();
            }
            model::Teardown::CloseAgent | model::Teardown::Restart | model::Teardown::Stop | model::Teardown::Suspend => {}
        }
    }

    pub(super) fn repository<'a>(&'a self, state: &'a State, folder: &model::Folder) -> Option<&'a Dir> {
        super::queries::owner(state, &self.teams, &folder.path, folder.branch.as_deref())
            .filter(|r| r.ticket.repo == folder.repo)
            .and_then(|r| r.ticket.plan.as_ref()).map(|plan| &plan.common).or(self.space.as_ref())
    }

    pub(super) fn removing(&self) -> impl Iterator<Item = &crate::domain::journal::Ticket> {
        self.plan.iter().flatten().filter_map(|item| {
            if !matches!(item.status, StepStatus::Running(_)) || !matches!(item.step, Step::Checkout { .. }) { return None }
            let removal = &self.removals[item.removal?];
            Some(&removal.owner.as_ref()?.ticket)
        })
    }

    /// The folders it may delete.
    pub fn deleting(&self) -> Vec<Dir> {
        self.consent.folders.iter().map(|folder| folder.path.clone()).collect()
    }

    /// Whether what `pane` runs in `dir`, or a plugin when none, goes with a
    /// folder it deletes. A plugin's goes from anywhere under it, an agent's
    /// from the folder itself: below it a team that stays may work.
    fn takes(&self, pane: Option<PaneId>, dir: Option<&Dir>) -> bool {
        !self.restored && dir.is_some_and(|dir| self.consent.folders.iter().any(|folder| &folder.path == dir || (pane.is_none() && folder.path.contains(dir))))
    }

    /// This session is in its scope.
    pub fn covers(&self, op: &Op, session: &Session) -> bool {
        if self.phase == TearPhase::Abandoned {
            return false;
        }
        let pane = session.owner.pane().is_some_and(|pane| self.panes.contains(&pane));
        let workspace = self.whole_workspace() && session.workspace.as_ref() == Some(&op.workspace);
        pane || workspace || self.takes(session.owner.pane(), session.dir.as_ref())
    }

    /// A named restart can stop only the session observed by its caller.
    /// A slot already finished has no process to stop.
    fn stops(&self, op: &Op, id: super::SessionId, row: &Session) -> bool {
        if let Some(change) = &self.assignment {
            return change.terminal == Some(id) && self.covers(op, row);
        }
        self.covers(op, row) && self.restart_target.as_ref().is_none_or(|target| {
            matches!(target.slot, super::start::Slot::Live { session, .. } if session == id)
        })
    }

    /// A pane-only stop cannot reach a plugin or another pane. Broader
    /// teardowns also cover workspace and folder owners. In either case
    /// preserve session order and check the exact named target.
    fn stopping<'a>(&'a self, state: &'a State, op: &'a Op) -> impl Iterator<Item = super::SessionId> + 'a {
        let single = match self.panes.as_slice() {
            [pane] if !self.whole_workspace() && self.consent.folders.is_empty() => Some(*pane),
            _ => None,
        };
        let pane = single.and_then(|id| state.sessions.on(id)).into_iter().flatten();
        let all = single.is_none().then(|| state.sessions.open()).into_iter().flatten();
        let targeted = pane.map(move |id| (id, &state.sessions[id]));
        targeted.chain(all).filter_map(move |(&id, row)| self.stops(op, id, row).then_some(id))
    }

    fn progress_to_write(&self) -> CloseProgress {
        match self.resolving {
            None => self.progress.clone(),
            Some(action) => CloseProgress {
                name: self.progress.name.clone(),
                attempt: self.progress.attempt + 1,
                keep: action == CloseAction::Keep,
                ..CloseProgress::default()
            },
        }
    }

    /// The entry it keeps on disk, once its membership is final.
    pub fn journaled(&self) -> Option<Work> {
        if matches!(self.phase, TearPhase::Queued | TearPhase::Abandoned) {
            return None;
        }
        match self.kind {
            model::Teardown::Restart | model::Teardown::Stop | model::Teardown::Suspend => None,
            model::Teardown::Archive => Some(Work::Archive { panes: self.panes.clone() }),
            model::Teardown::CloseAgent | model::Teardown::Disband | model::Teardown::CloseWorkspace => Some(Work::Close {
                progress: self.progress_to_write(),
                target: self.target.clone(),
                teams: self.teams.clone(),
                panes: self.panes.clone(),
                consent: self.consent.clone(),
                removals: self.removals.clone(),
                space: self.space.clone(),
            }),
        }
    }

    fn journals(&self) -> bool {
        !matches!(self.kind, model::Teardown::Restart | model::Teardown::Stop | model::Teardown::Suspend)
    }
}

/// The workspace row is already gone. Only offer a choice once all other
/// cleanup and owner commands have settled and the failure itself is durable.
pub(super) fn close_failure(state: &State, id: OpId, op: &Op) -> Option<CloseFailure> {
    let t = op.teardown()?;
    if (!op.owed && t.resolving.is_none()) || t.kind != model::Teardown::CloseWorkspace || t.progress.failures.is_empty() {
        return None;
    }
    let can_resolve = t.resolving.is_none() && t.phase == TearPhase::Cleaning && !t.progress.keep && t.progress.attempt < u32::MAX
        && state.boot.cleans() && !state.usage.unknown()
        && t.failed.is_empty() && !op.sent.iter().any(|sent| sent.cmd.forgets() && sent.rejected().is_some())
        && runnable(t).next().is_none() && op.all_settled(state.saved)
        && super::rows::saved(op, state.saved) && durable(id, op, state.saved);
    Some(CloseFailure {
        workspace: op.workspace.clone(), name: t.progress.name.clone(), op: id, attempt: t.progress.attempt,
        can_resolve, failures: t.progress.failures.clone(),
    })
}

pub(super) fn resolve_close(state: &mut State, ask: AskId, workspace: WorkspaceId, id: OpId, attempt: u32, action: CloseAction) -> bool {
    let Some(failure) = state.ops.get(&id).and_then(|op| close_failure(state, id, op)) else { return false };
    if !failure.can_resolve || workspace != failure.workspace || attempt != failure.attempt {
        return false;
    }
    let op = state.ops.get_mut(&id).expect("close");
    op.teardown_mut().expect("close").resolving = Some(action);
    op.ask = Some(ask);
    op.owed = false;
    true
}

/// Until this write succeeds, the previous choice is still on offer if
/// storage fails. Neither a retry nor completion may race the write.
pub(super) fn resolution_written(op: &mut Op, id: OpId, saved: bool, fx: &mut Fx) {
    let Some(t) = op.teardown_mut().filter(|t| t.resolving.is_some()) else { return };
    let answer = if saved {
        t.progress = t.progress_to_write();
        if t.progress.keep {
            t.plan.clear();
        } else {
            for item in t.plan.iter_mut().flatten() {
                if item.status == StepStatus::Refused {
                    item.status = StepStatus::Due;
                }
            }
        }
        Answer::Accepted { op: id, minted: Minted::default() }
    } else {
        Answer::refused(model::Refusal::JournalUnavailable)
    };
    t.resolving = None;
    answer_op(op, fx, answer);
}

/// A creation, an archive, or a fork taken back whose hook is still out — a
/// Close may take each over, and is not refused at the door for it. Such a
/// fork hands its checkout over itself, to whichever Close has its pane.
pub fn taken_over_by_close(op: &Op) -> bool {
    match &op.kind {
        Kind::Create(create) => !op.owed && !create.uncertain(),
        Kind::Teardown(teardown) => teardown.kind == model::Teardown::Archive,
        Kind::Fork(fork) => fork.hook_outstanding(),
        _ => false,
    }
}

/// A Close took this operation over.
pub fn abandon(op: &mut Op, by: OpId) {
    match &mut op.kind {
        Kind::Create(create) => create.abandon(by),
        Kind::Teardown(teardown) if teardown.kind == model::Teardown::Archive => teardown.phase = TearPhase::Abandoned,
        _ => {}
    }
}

/// Whether anyone but `except` holds this very folder: a team placed there, a
/// live session in it, a launch admitted into it and not taken over by
/// `except`, a creation's ticket or candidate, another operation's deletion.
pub fn folder_held(state: &State, dir: &Dir, except: Option<OpId>) -> bool {
    super::managed::reserved(state, dir) || held(state, except, |at| at == dir)
}

/// The same of a checkout to be removed, where a holder anywhere under it
/// counts: the removal takes that folder too.
pub fn checkout_held(state: &State, dir: &Dir, except: Option<OpId>) -> bool {
    state.world.folders().any(|folder| dir.overlaps(&folder.path))
        || recorded_starts(state, except).any(|start| dir.overlaps(start))
        || super::managed::reserved(state, dir) || held(state, except, |at| dir.contains(at))
}

/// The folders the session history holds against a removal by `op`. A
/// workspace's close deletes that workspace's history with it, so once the
/// deck is saved without the workspace its own records hold nothing.
pub(super) fn recorded_starts(state: &State, op: Option<OpId>) -> impl Iterator<Item = &Dir> {
    let ended = op.and_then(|id| state.ops.get(&id)).filter(|op| {
        op.teardown().is_some_and(|t| t.kind == model::Teardown::CloseWorkspace && t.phase == TearPhase::Cleaning)
            && op.sent.iter().any(|sent| matches!(&sent.cmd, Cmd::RemoveWorkspace { workspace } if workspace == &op.workspace))
            && super::rows::saved(op, state.saved)
    });
    state.usage.starts(ended.map(|op| &op.workspace))
}

fn held(state: &State, except: Option<OpId>, meets: impl Fn(&Dir) -> bool) -> bool {
    if state.usage.unknown() {
        return true;
    }
    let leaving: BTreeSet<TeamId> = except
        .and_then(|id| state.ops.get(&id))
        .map(|op| op.scope().teams.into_iter().collect())
        .unwrap_or_default();
    let teams = state.world.teams.iter().any(|(id, team)| !leaving.contains(id) && team.at.folder().is_some_and(&meets));
    let sessions = state.sessions.open().values().any(|session| {
        session.dir.as_ref().is_some_and(&meets)
            && !except.and_then(|id| state.ops.get(&id)).is_some_and(|op| matches!(&op.kind, Kind::Teardown(t) if t.covers(op, session)))
    });
    // Admitted, not yet a session: the process may cross into the folder at
    // any moment, unless the asking teardown took the launch to its boundary.
    let launches = state.attempts.values().any(|attempt| attempt.dir.as_ref().is_some_and(&meets) && (attempt.by.is_none() || attempt.by != except));
    let ops = state.ops.iter().any(|(&id, op)| Some(id) != except && (op.scope().held_folders().any(|dir| meets(&dir)) || super::create::holds_folder(op, &meets)));
    teams || sessions || launches || ops || state.writers.values().any(|write| write.dir.as_ref().is_some_and(&meets))
}

impl Op {
    pub fn teardown(&self) -> Option<&Teardown> {
        match &self.kind {
            Kind::Teardown(teardown) => Some(teardown),
            _ => None,
        }
    }

    pub fn teardown_mut(&mut self) -> Option<&mut Teardown> {
        match &mut self.kind {
            Kind::Teardown(teardown) => Some(teardown),
            _ => None,
        }
    }
}

fn teardown_mut(state: &mut State, id: OpId) -> Option<&mut Teardown> {
    state.ops.get_mut(&id)?.teardown_mut()
}

fn get(state: &State, id: OpId) -> Option<&Teardown> {
    state.ops.get(&id)?.teardown()
}

/// Whether this teardown's cleanup — deleting by consent, forgetting the
/// owners' data, taking plantings back — must wait for a launch whose deck
/// loaded for work. A quarantined deck is not that deck: the whole cleanup,
/// the owners' forgetting included, is held with its entry on disk.
fn cleanup_waits(state: &State, teardown: &Teardown) -> bool {
    let strategy = teardown.strategy();
    !state.boot.cleans() && (strategy.delete_by_consent || strategy.forget != Forget::Nothing || strategy.take_plantings)
}

pub fn advance(state: &mut State, id: OpId, fx: &mut Fx) {
    let Some(teardown) = get(state, id) else { return };
    if matches!(teardown.phase, TearPhase::Reading | TearPhase::Cleaning) && cleanup_waits(state, teardown) {
        if let Some(op) = state.ops.get_mut(&id) {
            op.owed = true;
        }
        return;
    }
    match teardown.phase {
        TearPhase::Queued => leave_queue(state, id, fx),
        TearPhase::Journaling => {
            if durable(id, &state.ops[&id], state.saved) {
                accepted(state, id, fx);
            }
        }
        TearPhase::RollingBack => {}
        TearPhase::Retiring => {
            let op = &state.ops[&id];
            // The page can have received a new prompt since admission.
            // Keep the old run until the page confirms the conditional
            // retirement. A timeout is never proof of retirement.
            if let Some(sent) = op.sent.iter().find(|sent| matches!(sent.cmd, Cmd::RetireSeat { .. })) {
                match sent.outcome {
                    None => return,
                    Some(Outcome::Applied { .. }) => {
                        super::start::restarted(state, teardown.panes[0], id, RestartMode::Resume, None);
                        return begin_stopping(state, id);
                    }
                    _ => return refuse_busy(state, id, fx),
                }
            }
            let retired = op.sent.iter().all(|sent| !matches!(sent.cmd, Cmd::Retire { .. }) || sent.answered());
            if retired || teardown.waited.retire {
                begin_stopping(state, id);
            }
        }
        TearPhase::Stopping => {
            if stopped(state, id) && super::rows::saved(&state.ops[&id], state.saved) {
                after_stop(state, id);
            }
        }
        TearPhase::Reading => {
            if teardown.reading.is_empty() && durable(id, &state.ops[&id], state.saved) {
                plan_steps(state, id);
            }
        }
        TearPhase::Cleaning => clean(state, id, fx),
        TearPhase::Abandoned => {
            // It ends once nothing it started is still out: its journal
            // write, and what it asked of the owners — a slot it let go of
            // is one the page may not have emptied yet, and nobody else asks.
            let op = &state.ops[&id];
            if op.book.as_ref().is_none_or(|book| book.flying.is_none()) && op.all_settled(state.saved) {
                finish(state, id);
            }
        }
    }
}

fn refuse_busy(state: &mut State, id: OpId, fx: &mut Fx) {
    answer_op(state.ops.get_mut(&id).expect("the op"), fx, Answer::refused(model::Refusal::Busy));
    finish(state, id);
}

fn leave_queue(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = &state.ops[&id];
    let Kind::Teardown(teardown) = &op.kind else { return };
    let teams: BTreeSet<TeamId> = teardown.teams.iter().cloned().collect();
    let mut touched = teams.clone();
    if teardown.kind == model::Teardown::CloseAgent {
        if let Some(team) = teardown.panes.first().and_then(|pane| state.world.panes.get(pane)).map(|row| row.team.clone()) {
            touched.insert(team);
        }
    }
    match capture::membership(state, id, &op.workspace, &touched, teardown.whole_workspace()) {
        capture::Membership::Blocked => {
            super::create::release_creations(state, id, fx);
            return refuse_busy(state, id, fx);
        }
        capture::Membership::Changing => return,
        capture::Membership::Settled => {}
    }
    if let Some(target) = &teardown.restart_target {
        if !super::start::restart_stands(state, teardown.panes[0], target) {
            return refuse_busy(state, id, fx);
        }
    }
    if let Some(assignment) = &teardown.assignment {
        let pane = teardown.panes[0];
        let starting = state.attempts.values().any(|attempt| attempt.owner.pane() == Some(pane));
        let preparing = assignment.terminal.is_none() && state.starts.rows.get(&pane).is_some_and(|row| {
            // A normal exit retains Started for the exit verdict. An admitted
            // launch still about to appear is covered by attempts above.
            row.debt.is_some() || row.step.is_some() || !matches!(row.stage, super::start::Stage::Held { .. } | super::start::Stage::Started { .. })
        });
        if super::launch::unconfirmed(state, pane) || !super::launch::sessions_match(state, pane, assignment.terminal) || starting || preparing {
            return refuse_busy(state, id, fx);
        }
        if let Some(terminal) = assignment.terminal {
            use model::SeatActivity::{Ready, Done, Failed};
            let Some(activity @ (Ready | Done | Failed)) = assignment.activity else {
                return refuse_busy(state, id, fx);
            };
            let Some(expected_open) = super::start::running_open(state, pane, terminal) else {
                return refuse_busy(state, id, fx);
            };
            let op = state.ops.get_mut(&id).expect("the op");
            op.teardown_mut().expect("role change").phase = TearPhase::Retiring;
            op.send(Cmd::RetireSeat { pane, terminal, expected_open, activity });
            return;
        }
    }
    let world = state.world.clone();
    let workspace = op.workspace.clone();
    let Some(teardown) = teardown_mut(state, id) else { return };
    teardown.capture(&world, &workspace);
    if teardown.journals() {
        teardown.phase = TearPhase::Journaling;
    } else {
        // Retire revokes the launch's reporting channel. Commit the
        // decision before sending it: a late acknowledgement must never
        // leave a live process behind with its channel revoked.
        let target = teardown.restart_target.clone();
        let (kind, panes, mode, put_back) = (teardown.kind, teardown.panes.clone(), teardown.restart_mode, teardown.put_back);
        let restart = teardown.assignment.is_none();
        if teardown.assignment.is_none() {
            answer_op(state.ops.get_mut(&id).expect("the op"), fx, Answer::Accepted { op: id, minted: Minted::default() });
        }
        match kind {
            model::Teardown::Restart if restart => {
                for pane in panes {
                    super::start::restarted(state, pane, id, mode, target.as_ref());
                }
            }
            _ if put_back || !restart => {}
            _ => super::start::stopping(state, &panes),
        }
        begin_retiring(state, id);
    }
}

/// The entry is on disk: the door hears «accepted», the targets are
/// forgotten, the launch state retires them.
fn accepted(state: &mut State, id: OpId, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    answer_op(op, fx, Answer::Accepted { op: id, minted: Minted::default() });
    let workspace = op.workspace.clone();
    let Some(teardown) = op.teardown() else { return };
    let (teams, panes, kind) = (teardown.teams.clone(), teardown.panes.clone(), teardown.kind);
    match kind {
        model::Teardown::CloseWorkspace => {
            state.forgotten.workspaces.insert(workspace);
            state.forgotten.teams.extend(teams);
            state.forgotten.panes.extend(panes.iter().copied());
        }
        model::Teardown::Disband => {
            state.forgotten.teams.extend(teams);
            state.forgotten.panes.extend(panes.iter().copied());
        }
        model::Teardown::CloseAgent => state.forgotten.panes.extend(panes.iter().copied()),
        model::Teardown::Archive | model::Teardown::Restart | model::Teardown::Stop | model::Teardown::Suspend => {}
    }
    super::start::stopping(state, &panes);
    begin_retiring(state, id);
}

fn begin_retiring(state: &mut State, id: OpId) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    let workspace = op.workspace.clone();
    let Some(teardown) = op.teardown_mut() else { return };
    teardown.phase = TearPhase::Retiring;
    if teardown.restored {
        // A pane of a past launch has nothing launched in this one.
        teardown.waited.retire = true;
        return;
    }
    let expected_open = teardown.restart_target.as_ref().and_then(|target| target.slot.open());
    for pane in teardown.panes.clone() {
        op.send(Cmd::Retire { workspace: workspace.clone(), pane, expected_open });
    }
}

/// Only the local agents the archive suspends appear in the preview.
/// A remote client's slot also empties, so it must wait for Resume after
/// Restore without marking the agent on the server suspended.
#[derive(Default)]
pub(super) struct ArchiveMarks {
    pub suspend: Vec<PaneId>,
    park: Vec<PaneId>,
}

pub(super) fn archive_marks(world: &World, workspace: &WorkspaceId) -> ArchiveMarks {
    let mut marks = ArchiveMarks::default();
    for (&pane, row) in &world.panes {
        if &row.workspace != workspace || row.suspended {
            continue;
        }
        if row.remote {
            marks.park.push(pane);
        } else if world.teams.get(&row.team).is_none_or(|team| TeamPhase::of_folder(&team.at) == TeamPhase::Live) {
            marks.suspend.push(pane);
        }
    }
    marks
}

/// The deck's rows go; unspent launch permits are revoked; admitted
/// launches are taken over for the start boundary.
fn begin_stopping(state: &mut State, id: OpId) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    let workspace = op.workspace.clone();
    // Marked once: a list named again later would name none of the panes
    // the first one already marked.
    let marked = op.sent.iter().any(|sent| matches!(sent.cmd, Cmd::MarkArchived { .. }));
    let Some(teardown) = op.teardown_mut() else { return };
    teardown.phase = TearPhase::Stopping;
    let rows = teardown.strategy().rows;
    let (teams, panes) = (teardown.teams.clone(), teardown.panes.clone());
    let deck: Vec<Cmd> = match rows {
        Rows::RemovePane => panes.iter().map(|&pane| Cmd::RemovePane { workspace: workspace.clone(), pane }).collect(),
        Rows::RemoveTeam => teams.iter().map(|team| Cmd::RemoveTeam { workspace: workspace.clone(), team: team.clone() }).collect(),
        Rows::RemoveWorkspace => vec![Cmd::RemoveWorkspace { workspace: workspace.clone() }],
        Rows::MarkArchived if marked => Vec::new(),
        Rows::MarkArchived => {
            let marks = if teardown.restored { ArchiveMarks::default() } else { archive_marks(&state.world, &workspace) };
            vec![Cmd::MarkArchived { workspace: workspace.clone(), panes: marks.suspend, park: marks.park }]
        }
        Rows::MarkStopped => {
            let instance = teardown.stop_instance.as_ref().expect("Stop has a workspace instance");
            panes.iter().map(|&pane| Cmd::MarkStopped { workspace: workspace.clone(), instance: instance.clone(), pane }).collect()
        }
        Rows::MarkSuspended => panes.iter().map(|&pane| Cmd::MarkSuspended { workspace: workspace.clone(), pane, put_back: teardown.put_back }).collect(),
        Rows::Keep => Vec::new(),
    };
    for cmd in deck {
        op.send_once(cmd);
    }
    let snapshot = state.ops[&id].clone();
    let Kind::Teardown(teardown) = &snapshot.kind else { return };
    let in_scope = |owner: &LaunchOwner, ws: &WorkspaceId, dir: Option<&Dir>| {
        owner.pane().is_some_and(|pane| teardown.panes.contains(&pane))
            || (teardown.whole_workspace() && ws == &snapshot.workspace)
            || teardown.takes(owner.pane(), dir)
    };
    state.permits.retain(|_, permit| match &permit.owner {
        Some(owner) => !in_scope(owner, &permit.workspace, permit.dir.as_ref()),
        None => true,
    });
    // Added to what it already waits for: the launches an operation it took
    // over had taken to the boundary are its own since.
    let State { ops, attempts, .. } = state;
    if let Some(teardown) = ops.get_mut(&id).and_then(Op::teardown_mut) {
        teardown.boundary.take(attempts, id, |row| in_scope(&row.owner, &row.workspace, row.dir.as_ref()));
    }
}

/// Every session it covers is over, every launch it took over is settled at
/// the start boundary, the leases given before it are back — or their waits
/// ran out.
fn stopped(state: &State, id: OpId) -> bool {
    let op = &state.ops[&id];
    let Kind::Teardown(teardown) = &op.kind else { return false };
    let sessions = teardown.stopping(state, op).next().is_none();
    let boundary = teardown.boundary.settled(&state.attempts);
    let leases = (teardown.waited.leases || !leases_out(state, op, teardown))
        && !writes_out(state, op, teardown, state.writers.values());
    let creations = !state.ops.iter().any(|(&other, op)| other != id && super::create::still_creating_for(op, &teardown.teams));
    let joined = teardown.joined.iter().all(|child| joined_done(state, *child));
    let forks = !teardown.ends_forks() || !super::create::fork_alive_over(state, id, &teardown.panes);
    // A receipt may outrun the page facts. A Ready pane with an empty
    // slot would otherwise start itself again when the capture is released.
    let parked = teardown.kind != model::Teardown::Stop || op.sent.iter().rev().find_map(|sent| {
        let Cmd::MarkStopped { workspace, instance, pane } = &sent.cmd else { return None };
        let written = sent.outcome.as_ref().and_then(|outcome| outcome.revision());
        Some(state.starts.facts.as_ref().is_some_and(|facts| {
            written.is_some_and(|revision| facts.deck_rev >= revision) && facts.panes.get(pane).is_some_and(|fact| {
                &fact.workspace == workspace && &fact.instance == instance && fact.idle == model::StartIdle::Parked
            })
        }))
    }).unwrap_or(false);
    sessions && boundary && leases && creations && joined && forks && parked
}

/// A joined operation is done enough once its sessions are stopped and its
/// rows gone; its debts are its own.
fn joined_done(state: &State, child: OpId) -> bool {
    match state.ops.get(&child).map(|op| &op.kind) {
        Some(Kind::Teardown(teardown)) => {
            matches!(teardown.phase, TearPhase::Reading | TearPhase::Cleaning)
        }
        _ => true,
    }
}

fn leases_out(state: &State, op: &Op, teardown: &Teardown) -> bool {
    writes_out(state, op, teardown, state.permits.values())
}

fn writes_out<'a>(state: &State, op: &Op, teardown: &Teardown, mut permits: impl Iterator<Item = &'a super::Permit>) -> bool {
    let folders = folders_of(state, op, teardown);
    permits.any(|permit| {
        // A writer admitted on a sibling checkout may not have acquired
        // the Git lock yet. Its name change must settle before ReadBranches.
        let changing_names = !permit.branches.is_empty()
            && teardown.consent.folders.iter().any(|folder| {
                super::create::spaces_overlap(permit.space.as_ref(), teardown.repository(state, folder))
            });
        permit.owner.is_none()
            && (changing_names || permit.dir.as_ref().is_some_and(|dir| folders.contains(dir)) || (teardown.whole_workspace() && permit.workspace == op.workspace))
    })
}

/// The folders its teams and panes run in.
fn folders_of(state: &State, op: &Op, teardown: &Teardown) -> BTreeSet<Dir> {
    let mut folders: BTreeSet<Dir> = teardown.teams.iter().filter_map(|team| state.world.team_cwd(team)).collect();
    folders.extend(teardown.panes.iter().filter_map(|pane| state.world.pane_cwd(pane)));
    if teardown.whole_workspace() {
        if let Some(ws) = state.world.workspaces.get(&op.workspace) {
            folders.extend(ws.folders.iter().map(|folder| folder.path.clone()));
        }
    }
    folders.extend(teardown.progress.disarm.iter().cloned());
    folders.extend(teardown.deleting());
    folders.retain(|dir| !teardown.done.contains(&Step::Checkout { path: dir.clone() }));
    folders
}

fn after_stop(state: &mut State, id: OpId) {
    let cleans = state.boot.cleans();
    let Some(teardown) = get(state, id) else { return };
    let mut reading = BTreeSet::new();
    if teardown.strategy().delete_by_consent && cleans && !teardown.progress.keep {
        for folder in &teardown.consent.folders {
            if teardown.removals.iter().any(|removal| removal.path == folder.path) {
                continue;
            }
            reading.insert(folder.path.clone());
        }
    }
    let Some(teardown) = teardown_mut(state, id) else { return };
    teardown.reading = reading;
    teardown.phase = TearPhase::Reading;
    release(state, id);
    let op = state.ops.get_mut(&id).expect("the op");
    if let Some(teardown) = op.teardown() {
        if let Some(assignment) = &teardown.assignment {
            op.send_once(Cmd::AssignSeat { workspace: op.workspace.clone(), pane: teardown.panes[0], assignment: assignment.clone(), assignment_uuid: teardown.assignment_uuid.clone() });
        }
    }
}

/// Its sessions are over: the launch lets go of what it holds for each pane's
/// process — the slot a next launch of the pane would find taken, whatever
/// state the process left it in. Keyed by the pane: a slot can hold no
/// session (a launch cancelled at the start boundary), and none of its panes
/// gets a new one while this lives. A workspace it forgets lets go of the
/// terminals its plugins kept too, their sessions over with the rest. A pane
/// or a plugin of a past launch has nothing held in this one.
fn release(state: &mut State, id: OpId) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    let workspace = op.workspace.clone();
    let Some(teardown) = op.teardown() else { return };
    // Clearing an exited or failed slot would look like a new pane and
    // cause an automatic launch when its workspace is on screen.
    if teardown.restored || teardown.assignment.as_ref().is_some_and(|change| change.terminal.is_none()) {
        return;
    }
    // A teardown that keeps its rows replaces its pane's process in place.
    let in_place = teardown.strategy().rows == Rows::Keep;
    let plugins = teardown.strategy().forget == Forget::Workspace;
    let expected_open = teardown.restart_target.as_ref().and_then(|target| target.slot.open()).or_else(|| {
        op.sent.iter().find_map(|sent| match sent.cmd {
            Cmd::RetireSeat { expected_open, .. } => Some(expected_open),
            _ => None,
        })
    });
    for pane in teardown.panes.clone() {
        op.send(Cmd::Release { workspace: workspace.clone(), pane, in_place, expected_open });
    }
    if plugins {
        op.send(Cmd::ReleasePlugins { workspace });
    }
}

pub fn branches_read(state: &mut State, id: OpId, path: Dir, result: Result<Vec<(String, String)>, String>, fx: &mut Fx) {
    let Some(op) = state.ops.get(&id) else { return };
    let Some(teardown) = op.teardown() else { return };
    let Some(folder) = teardown.consent.folders.iter().find(|f| f.path == path).cloned() else { return };
    let owner = super::queries::owner(state, &teardown.teams, &path, folder.branch.as_deref()).filter(|r| {
        r.workspace == op.workspace && r.ticket.repo == folder.repo
    }).cloned().map(Box::new);
    let Some(teardown) = teardown_mut(state, id) else { return };
    if teardown.phase != TearPhase::Reading || !teardown.reading.remove(&path) {
        return;
    }
    let observed = result.unwrap_or_else(|error| {
        fx.warn(Warning::BranchesUnread { op: id, path: path.clone(), error });
        Vec::new()
    });
    // The checkout's current reflog cannot grant ownership of any
    // other branch, even one first seen in this checkout.
    let observations = observed.into_iter().filter(|(name, token)| {
        owner.as_ref().is_some_and(|r| &r.ticket.branch == name && r.ticket.birth.as_ref().is_some_and(|b| {
            b.branch_proven && b.branch_observation.as_ref() == Some(token)
        }))
    }).collect();
    let branches = folder.branch.into_iter().collect();
    teardown.removals.push(Removal { owner, repo: folder.repo, path, branches, observations });
}

/// The steps of the cleanup, in their order: plantings out, checkouts, then
/// branches; the workspace's stores; the owners' forgetting. Plantings go
/// only from a folder nobody else is in, the workspace's own included: a
/// step takes all of a folder's, and whoever stays there reads them.
fn plan_steps(state: &mut State, id: OpId) {
    let op = state.ops[&id].clone();
    let Kind::Teardown(teardown) = &op.kind else { return };
    let strategy = teardown.strategy();
    let mut plan: Vec<Option<Planned>> = Vec::new();
    let mut add = |step: Step, removal: Option<usize>, status| {
        let unverified = removal.is_some_and(|i| teardown.unverified.get(i) == Some(&true));
        plan.push(Some(Planned { step, removal, unverified, status }));
    };
    if strategy.take_plantings && state.boot.cleans() {
        for dir in folders_of(state, &op, teardown) {
            if !folder_held(state, &dir, Some(id)) {
                add(Step::Disarm { dir }, None, StepStatus::Due);
            }
        }
    }
    if !teardown.progress.keep {
        for (index, removal) in teardown.removals.iter().enumerate() {
            let checkout = Step::Checkout { path: removal.path.clone() };
            add(checkout, Some(index), StepStatus::Due);
            for name in &removal.branches {
                add(Step::Branch { repo: removal.repo.clone(), name: name.clone() }, Some(index), StepStatus::AfterCheckout);
            }
        }
    }
    if strategy.forget == Forget::Workspace && state.boot.cleans() {
        add(Step::Stores, None, StepStatus::Due);
    }
    if teardown.restored {
        plan::restore(&mut plan, &teardown.done, &teardown.progress.failures);
    }
    let workspace = op.workspace.clone();
    let mut forget = Vec::new();
    match strategy.forget {
        Forget::Nothing => {}
        Forget::PaneMail | Forget::Team => {
            forget.extend(teardown.panes.iter().map(|&pane| Cmd::ForgetPaneMail { workspace: workspace.clone(), pane }));
        }
        Forget::Workspace => {
            forget.push(Cmd::ForgetBoards { workspace: workspace.clone() });
            forget.extend(teardown.panes.iter().map(|&pane| Cmd::ForgetPaneMail { workspace: workspace.clone(), pane }));
        }
    }
    let Some(op) = state.ops.get_mut(&id) else { return };
    for cmd in forget {
        op.send_once(cmd);
    }
    let Some(teardown) = op.teardown_mut() else { return };
    teardown.plan = plan;
    teardown.unverified.clear();
    teardown.phase = TearPhase::Cleaning;
}

/// The next steps of the plan that may run now: a checkout's branches only
/// once the checkout is gone, checkouts only once the plantings are out.
fn runnable(teardown: &Teardown) -> impl Iterator<Item = (usize, &Planned)> {
    let disarming = teardown.plan.iter().flatten().any(|item| matches!(item.step, Step::Disarm { .. }));
    teardown.plan.iter().enumerate().filter_map(|(i, item)| Some((i, item.as_ref()?))).filter(move |(_, item)| {
        (!disarming || item.removal.is_none()) && matches!(item.status, StepStatus::Due | StepStatus::Running(_))
    })
}

fn clean(state: &mut State, id: OpId, fx: &mut Fx) {
    let saved = state.saved;
    let op = &state.ops[&id];
    let teardown = op.teardown().expect("cleanup");
    if teardown.resolving.is_some() {
        return;
    }
    let mut dispatch = Vec::new();
    let mut branch_ready = None;
    let mut failures = Vec::new();
    for (index, item) in runnable(teardown) {
        if item.status != StepStatus::Due { continue }
        let Some(i) = item.removal else { continue };
        let removal = &teardown.removals[i];
        let refused = match &item.step {
            Step::Checkout { path } => removal.owner.is_none() || checkout_held(state, path, Some(id)),
            Step::Branch { name, .. } => !removal.observations.get(name).is_some_and(|token| {
                removal.owner.as_ref().and_then(|owner| owner.ticket.birth.as_ref())
                    .is_some_and(|b| b.branch_proven && b.branch_observation.as_ref() == Some(token))
            }),
            _ => continue,
        };
        if item.unverified || refused {
            let reason = if item.unverified {
                CloseGitReason::Unknown
            } else {
                CloseGitReason::Refused { code: keepdeck_lifecycle_api::worktree::Failure::Stale }
            };
            let error = CleanError { reason, detail: "git_worktree_changed".into() };
            failures.push((index, error));
            continue;
        }
        if matches!(item.step, Step::Checkout { .. }) || *branch_ready.get_or_insert_with(|| durable(id, op, saved)) {
            dispatch.push(index);
        }
    }
    // A long legacy reflog can refuse many deletions at once. Settle
    // those refusals in one pass before dispatching the remaining work.
    if !failures.is_empty() {
        let op = state.ops.get_mut(&id).expect("cleanup");
        for (index, error) in failures {
            record_step(op, id, index, Err(error), fx);
        }
        return;
    }
    if !dispatch.is_empty() {
        // A batch shares the same observation. A later dispatch, including
        // a retry, must always take another one.
        let protected = Arc::new(super::managed::protection(state, id, teardown.teams.iter().cloned().collect(), teardown.panes.iter().copied().collect()));
        let teardown = teardown_mut(state, id).expect("cleanup");
        for index in dispatch {
            teardown.plan[index].as_mut().expect("due").status = StepStatus::Running(Arc::clone(&protected));
        }
        return;
    }
    if super::rows::settlement_refused(op) {
        return;
    }
    let rows_settled = op.sent.iter().filter(|sent| sent.cmd.owner() == crate::domain::command::Owner::Deck).all(|sent| sent.settled(saved));
    if rows_settled {
        apply_world(state, id);
    }
    let op = &state.ops[&id];
    let Some(teardown) = op.teardown() else { return };
    // A step still to run — not one that waits on a failed one before it.
    if runnable(teardown).next().is_some() || !op.all_settled(saved) {
        return;
    }
    // An archive is put away last, once all of it is done or what is left of
    // it is owed: the deck says so, and what is owed. It says it again each
    // time that changes — a next launch's retry settles it again — and
    // before the operation is owed, so no owed archive is one the deck
    // still shows as being put away.
    if teardown.kind == model::Teardown::Archive {
        let disarm_owed = teardown.failed.iter().any(|step| matches!(step, Step::Disarm { .. }));
        let said = op.sent.iter().rev().find_map(|sent| match sent.cmd {
            Cmd::SettleArchive { disarm_owed, .. } => Some(disarm_owed),
            _ => None,
        });
        if said != Some(disarm_owed) {
            let op = state.ops.get_mut(&id).expect("the op");
            let workspace = op.workspace.clone();
            op.send(Cmd::SettleArchive { workspace, disarm_owed });
            return;
        }
    }
    let failed = teardown.failed.len() + teardown.progress.failures.len();
    if failed > 0 {
        // Owed once its entry holds what it did: an owed operation's entry is
        // not written again, and the next launch takes it up from there.
        if !durable(id, op, saved) {
            return;
        }
        state.ops.get_mut(&id).expect("the op").owed = true;
        fx.warn(Warning::StepsFailed { op: id, failed });
        return;
    }
    if teardown.restart_target.is_some() && !op.sent.iter().any(|sent| {
        matches!(sent.cmd, Cmd::Release { .. }) && matches!(sent.outcome, Some(Outcome::Applied { .. } | Outcome::Unchanged { .. }))
    }) {
        super::start::restart_failed(state, teardown.panes[0]);
    } else if let Some(sent) = op.sent.iter().find(|sent| matches!(sent.cmd, Cmd::AssignSeat { .. })) {
        let answer = match sent.rejected() {
            Some(why) => Answer::refused(model::Refusal::Rejected { why: why.clone() }),
            None => {
                // A failed assignment keeps the original Resume debt. Only a
                // saved seat with its binding cleared can start afresh.
                let revision = sent.outcome.as_ref().and_then(|outcome| outcome.revision());
                super::start::reassigned(state, teardown.panes[0], id, revision);
                Answer::Accepted { op: id, minted: Minted::default() }
            }
        };
        answer_op(state.ops.get_mut(&id).expect("the op"), fx, answer);
    }
    finish(state, id);
}

/// An archive over but for what it owes the next launch. It holds its
/// workspace from nothing but a Restore, which takes it over: what it owed
/// was taking KeepDeck's files out of folders back in use once restored —
/// and one that keeps failing must not keep the workspace away for good.
pub fn owed_archive(op: &Op) -> bool {
    // If removing the abandoned archive's entry failed, a fresh Restore
    // can try that removal again without repeating any cleanup.
    op.owed && op.teardown().is_some_and(|t| {
        t.kind == model::Teardown::Archive && matches!(t.phase, TearPhase::Cleaning | TearPhase::Abandoned)
    })
}

/// Once its deck commands are on disk, the machine's world follows.
fn apply_world(state: &mut State, id: OpId) {
    let Some(op) = state.ops.get(&id) else { return };
    let Kind::Teardown(teardown) = &op.kind else { return };
    let workspace = op.workspace.clone();
    match teardown.strategy().rows {
        Rows::RemovePane => {
            for pane in &teardown.panes {
                state.world.panes.remove(pane);
                state.assignments.remove(pane);
            }
        }
        Rows::RemoveTeam => {
            for team in &teardown.teams {
                state.world.teams.remove(team);
            }
            for pane in &teardown.panes {
                state.world.panes.remove(pane);
                state.assignments.remove(pane);
            }
        }
        Rows::RemoveWorkspace => {
            state.world.workspaces.remove(&workspace);
            state.world.teams.retain(|_, team| team.workspace != workspace);
            state.world.panes.retain(|id, pane| {
                if pane.workspace != workspace {
                    return true;
                }
                state.assignments.remove(id);
                false
            });
        }
        Rows::MarkArchived => {
            if let Some(ws) = state.world.workspaces.get_mut(&workspace) {
                ws.archived = true;
            }
            // The panes the deck marked: the list the command named.
            let marked = op.sent.iter().filter_map(|sent| match &sent.cmd {
                Cmd::MarkArchived { panes, .. } => Some(panes),
                _ => None,
            });
            for pane in marked.flatten() {
                if let Some(row) = state.world.panes.get_mut(pane) {
                    row.suspended = true;
                }
            }
        }
        Rows::MarkSuspended => {
            // A pane the deck would not put back down stays up, held.
            let refused: Vec<PaneId> = op
                .sent
                .iter()
                .filter(|sent| teardown.put_back && sent.rejected().is_some())
                .filter_map(|sent| match sent.cmd {
                    Cmd::MarkSuspended { pane, .. } => Some(pane),
                    _ => None,
                })
                .collect();
            for pane in teardown.panes.clone() {
                if refused.contains(&pane) {
                    super::start::put_back_refused(state, pane);
                } else if let Some(row) = state.world.panes.get_mut(&pane) {
                    row.suspended = true;
                }
            }
        }
        Rows::MarkStopped | Rows::Keep => {}
    }
}

fn record_step(op: &mut Op, id: OpId, index: usize, result: Result<(), CleanError>, fx: &mut Fx) {
    let Kind::Teardown(teardown) = &mut op.kind else { return };
    let slot = &mut teardown.plan[index];
    let item = slot.as_mut().expect("active step");
    let step = if result.is_err() && item.removal.is_some() && teardown.kind == model::Teardown::CloseWorkspace {
        item.status = StepStatus::Refused;
        item.step.clone()
    } else {
        let completed = slot.take().expect("active step");
        if result.is_ok() && matches!(completed.step, Step::Checkout { .. }) {
            // Every branch keeps its slot even when it was already done.
            let removal = completed.removal.expect("checkout");
            let count = teardown.removals[removal].branches.len();
            for branch in teardown.plan[index + 1..].iter_mut().take(count).flatten() {
                if branch.status == StepStatus::AfterCheckout {
                    branch.status = StepStatus::Due;
                }
            }
        }
        completed.step
    };
    match result {
        Ok(()) => teardown.done.push(step),
        Err(CleanError { reason, detail }) => {
            fx.warn(Warning::StepFailed { op: id, step: step.clone(), reason: detail.clone() });
            match (teardown.kind, step) {
                (model::Teardown::CloseWorkspace, Step::Checkout { path }) => {
                    teardown.progress.failures.push(CloseGitFailure::Checkout { path, reason });
                }
                (model::Teardown::CloseWorkspace, Step::Branch { repo, name }) => {
                    teardown.progress.failures.push(CloseGitFailure::Branch { repo, name, reason });
                }
                (model::Teardown::CloseWorkspace, Step::Disarm { dir }) => {
                    teardown.progress.disarm.insert(dir.clone());
                    teardown.failed.push(Step::Disarm { dir });
                }
                (_, step) => {
                    if let Step::Checkout { path } = &step {
                        op.sent.push(super::Sent::new(Cmd::WorktreeNotDeleted { workspace: op.workspace.clone(), path: path.clone(), reason: detail }));
                    }
                    teardown.failed.push(step);
                }
            }
        }
    }
}

pub fn step_done(state: &mut State, id: OpId, attempt: u32, slot: Option<usize>, step: Step, result: Result<(), CleanError>, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    if let Some(teardown) = op.teardown() {
        let Some(index) = slot else { return };
        let Some(Some(item)) = teardown.plan.get(index) else { return };
        if teardown.phase != TearPhase::Cleaning || teardown.progress.attempt != attempt || item.step != step {
            return;
        }
        match (&item.status, item.removal) {
            (StepStatus::Running(_), Some(_)) | (StepStatus::Due, None) => return record_step(op, id, index, result, fx),
            _ => return,
        }
    }
    if slot.is_some() || attempt != 0 { return }
    let workspace = op.workspace.clone();
    match &mut op.kind {
        Kind::RemoveUnheld(unheld) => {
            if !unheld.running.as_ref().is_some_and(|(active, _)| active == &step) {
                return;
            }
            unheld.running = None;
            match result {
                Ok(()) => unheld.done.push(step),
                Err(CleanError { detail: reason, .. }) => {
                    fx.warn(Warning::StepFailed { op: id, step, reason: reason.clone() });
                    unheld.failed = true;
                    // Said, as a close says a checkout it could not take: the
                    // person asked for it to go and it stands — a tag refused
                    // keeps it too, since its commit would not be kept.
                    let path = unheld.path.clone();
                    op.sent.push(super::Sent::new(Cmd::WorktreeNotDeleted { workspace, path, reason }));
                }
            }
        }
        Kind::Fork(fork) => super::create::fork_step_done(fork, step, result.map_err(|e| e.detail), fx, id),
        Kind::Reconcile(reconcile) => {
            if let Err(reason) = result {
                fx.warn(Warning::StoresKept { op: id, reason: reason.detail });
            }
            super::boot::reconcile_done(reconcile);
        }
        _ => {}
    }
}

pub fn waited(state: &mut State, id: OpId, timer: &Timer) {
    let Some(teardown) = teardown_mut(state, id) else { return };
    match timer {
        Timer::Retire { .. } if teardown.phase == TearPhase::Retiring => teardown.waited.retire = true,
        Timer::Leases { .. } if teardown.phase == TearPhase::Stopping => teardown.waited.leases = true,
        _ => {}
    }
}

pub fn work(state: &State, id: OpId, op: &Op, teardown: &Teardown, mut owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    match teardown.phase {
        TearPhase::Retiring if !teardown.waited.retire && teardown.assignment.as_ref().and_then(|change| change.terminal).is_none() => {
            owed = owed.after(RETIRE_WAIT, Event::Timer(Timer::Retire { op: id }));
        }
        TearPhase::Stopping => {
            for session in teardown.stopping(state, op) {
                owed = owed.run(Effect::Stop { session });
            }
            owed = teardown.boundary.work(id, owed);
            if !teardown.waited.leases && leases_out(state, op, teardown) {
                owed = owed.after(LEASE_WAIT, Event::Timer(Timer::Leases { op: id }));
            }
        }
        TearPhase::Reading => {
            for path in &teardown.reading {
                if let Some(folder) = teardown.consent.folders.iter().find(|folder| &folder.path == path) {
                    owed = owed.run(Effect::ReadBranches { op: id, repo: folder.repo.clone(), path: path.clone() });
                }
            }
        }
        TearPhase::Cleaning => {
            for (slot, item) in runnable(teardown) {
                let how = match &item.step {
                    Step::Checkout { .. } | Step::Branch { .. } => {
                        let StepStatus::Running(protected) = &item.status else { continue };
                        let Some(owner) = item.removal.and_then(|i| teardown.removals[i].owner.as_ref()) else { continue };
                        let ticket = Box::new(owner.ticket.clone());
                        let protected = Arc::clone(protected);
                        if matches!(item.step, Step::Checkout { .. }) {
                            Clean::Checkout { ticket, protected }
                        } else {
                            Clean::BranchAt { ticket, protected }
                        }
                    }
                    Step::Disarm { dir } => Clean::Disarm { dir: dir.clone() },
                    Step::Stores => Clean::Stores { workspace: op.workspace.clone() },
                    Step::Discard | Step::Tag { .. } => continue,
                };
                owed = owed.run(Effect::Clean { op: id, attempt: teardown.progress.attempt, slot: Some(slot), step: item.step.clone(), how });
            }
        }
        _ => {}
    }
    owed
}

/// «Remove unheld»: one guarded operation — the folder captured, its HEAD
/// tagged if asked, the checkout removed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unheld {
    #[serde(default)]
    folder_id: Option<String>,
    #[serde(default)]
    selection: Option<String>,
    #[serde(default)]
    pub(super) running: Option<(Step, Box<crate::domain::doors::UnheldTarget>)>,
    pub path: Dir,
    pub tag: Option<String>,
    /// The repository it removes from, taken while its workspace stood. None
    /// only when restored from an old entry without it.
    pub repo: Option<Dir>,
    /// The person agreed to lose its uncommitted work.
    #[serde(default)]
    pub discard: bool,
    pub done: Vec<Step>,
    pub failed: bool,
    pub rolling_back: bool,
    pub answered: bool,
}

impl Unheld {
    pub fn new(path: Dir, tag: Option<String>, repo: Option<Dir>, discard: bool, selection: Option<String>, folder_id: Option<String>) -> Unheld {
        Unheld { folder_id, path, tag, repo, discard, selection, running: None, done: Vec::new(), failed: false, rolling_back: false, answered: false }
    }

    pub fn journaled(&self) -> Work {
        Work::RemoveUnheld { folder_id: self.folder_id.clone(), selection: self.selection.clone(), path: self.path.clone(), tag: self.tag.clone(), repo: self.repo.clone(), discard: self.discard }
    }

    pub(super) fn complete(&self) -> bool {
        self.done.contains(&Step::Checkout { path: self.path.clone() })
    }

    /// Older entries name the repository by its path alone.
    /// The native worker must also verify the exact listing observation.
    pub(super) fn source<'a>(&self, workspace: &'a Workspace) -> Option<&'a ProjectFolder> {
        let repo = self.repo.as_ref()?;
        match &self.folder_id {
            Some(id) => workspace.folder(id).filter(|folder| &folder.path == repo),
            None => workspace.folder_at(repo),
        }
    }

    pub(super) fn can_resume(&self) -> bool {
        self.selection.as_ref().is_some_and(|key| !key.is_empty()) && self.steps().starts_with(&self.done)
    }

    fn steps(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        if let Some(name) = &self.tag {
            steps.push(Step::Tag { path: self.path.clone(), name: name.clone() });
        }
        steps.push(Step::Checkout { path: self.path.clone() });
        steps
    }
}

pub fn advance_unheld(state: &mut State, id: OpId, fx: &mut Fx) {
    let ready = durable(id, &state.ops[&id], state.saved);
    let Some(op) = state.ops.get_mut(&id) else { return };
    let Kind::RemoveUnheld(unheld) = &mut op.kind else { return };
    if !ready {
        return;
    }
    if !unheld.answered {
        unheld.answered = true;
        answer_op(op, fx, Answer::Accepted { op: id, minted: Minted::default() });
        return;
    }
    let op = &state.ops[&id];
    let Kind::RemoveUnheld(unheld) = &op.kind else { return };
    // A step that would not go ends the removal once it is said: the checkout
    // stands — found dirty with nothing agreed to lose, or its tag refused —
    // and the person decides again. Kept owed, it would hold the folder
    // against that next ask and retry the same refusal at every launch.
    if unheld.failed {
        if op.sent.iter().all(|sent| sent.answered()) {
            finish(state, id);
        }
        return;
    }
    if unheld.complete() {
        return finish(state, id);
    }
    if unheld.running.is_some() || !state.boot.open() {
        return;
    }
    let Some(step) = unheld.steps().get(unheld.done.len()).cloned() else { return };
    let (Some(repo), Some(selection)) = (&unheld.repo, &unheld.selection) else { return };
    let source = state.world.workspaces.get(&op.workspace).and_then(|ws| unheld.source(ws));
    let stale = !state.boot.cleans() || state.sessions_down || source.is_none()
        || checkout_held(state, &unheld.path, Some(id));
    let target = crate::domain::doors::UnheldTarget {
        repo: repo.clone(),
        common: source.and_then(|folder| folder.common.clone()),
        path: unheld.path.clone(),
        selection: selection.clone(),
        tag: unheld.tag.clone(),
        discard: unheld.discard,
        protected: super::managed::protection(state, id, Default::default(), Default::default()),
    };
    let Kind::RemoveUnheld(job) = &mut state.ops.get_mut(&id).expect("removal").kind else { return };
    job.running = Some((step.clone(), Box::new(target)));
    if stale {
        step_done(state, id, 0, None, step, Err("git_worktree_changed".into()), fx);
    }
}

pub fn work_unheld(id: OpId, unheld: &Unheld, owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    let Some((step, target)) = &unheld.running else { return owed };
    let how = match step {
        Step::Tag { .. } => Clean::TagHead { target: target.clone() },
        Step::Checkout { .. } => Clean::Unheld { target: target.clone() },
        _ => return owed,
    };
    owed.run(Effect::Clean { op: id, attempt: 0, slot: None, step: step.clone(), how })
}
