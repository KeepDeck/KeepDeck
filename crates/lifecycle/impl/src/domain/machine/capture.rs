//! Who goes first: the arbiter's captures, read off the operations under way,
//! and the acceptance of an intent.
//!
//! Exclusive operations hold their pane, team, workspace or folder; whoever
//! took it first leads, and the next gets «already closing» or «busy». A
//! Close may take over a creation and an archive; a workspace close joins a
//! disband under way, a disband a member's close. Additive operations go one
//! after another and are refused only when their target is leaving or
//! archived — as where it stands says, the snapshot's one reading.

use super::create::{self, Seat};
use super::queries;
use super::snapshot::{Reading, TeamPhase, WorkspacePhase};
use super::teardown::{self, Teardown, Unheld};
use super::{answer_op, start, Fx, Kind, Op, Session, State};
use crate::domain::dir::Dir;
use crate::domain::ids::{AskId, OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::model::{self, Answer, Continuation, Intent, Landing, Minted, Refusal, RunId, Site};
use crate::domain::world::TeamAt;
use std::collections::BTreeSet;

/// What an operation holds against competing changes.
#[derive(Default)]
pub struct Scope {
    pub workspace: Option<WorkspaceId>,
    pub teams: BTreeSet<TeamId>,
    pub panes: BTreeSet<PaneId>,
    pub leaving: BTreeSet<Dir>,
    /// A resume or team change needs its destination intact until saved.
    pub destination: Option<Dir>,
}

impl Op {
    /// What this operation holds while it is under way.
    pub fn scope(&self) -> Scope {
        let mut scope = Scope::default();
        match &self.kind {
            Kind::Teardown(teardown) => {
                if teardown.whole_workspace() {
                    scope.workspace = Some(self.workspace.clone());
                }
                scope.teams.extend(teardown.teams.iter().cloned());
                scope.panes.extend(teardown.panes.iter().copied());
                scope.leaving.extend(teardown.deleting());
            }
            Kind::Create(create) => {
                scope.teams.insert(create.team.clone());
                scope.panes.extend(create.members.iter().map(|member| member.pane));
            }
            Kind::ChangeTeamTarget(change) => {
                scope.teams.insert(change.team.clone());
                scope.destination = change.granted().map(|target| target.resolved.clone());
            }
            Kind::MoveTeam(change) => {
                if !self.left_team() {
                    scope.teams.insert(change.team().clone());
                }
                scope.leaving.extend(change.places().cloned());
            }
            Kind::Fresh(change) => {
                scope.panes.insert(change.target.pane);
                scope.teams.insert(change.team.clone());
            }
            Kind::InspectProject(pending) if pending.adding() => {}
            Kind::InspectProject(_) | Kind::CreateWorkspace | Kind::Restore => scope.workspace = Some(self.workspace.clone()),
            Kind::RemoveUnheld(unheld) => {
                scope.leaving.insert(unheld.path.clone());
            }
            Kind::ManageWorktree(job) => {
                scope.teams.extend(job.request.team.iter().cloned());
                scope.leaving.insert(Dir::new(&job.request.ticket.path));
                scope.leaving.extend(job.destination());
            }
            // A fork taken back: its checkout is leaving, and nothing new is
            // let into it — until a Close took that checkout over.
            Kind::Fork(fork) => {
                if fork.stage == create::ForkStage::Undoing {
                    let own = fork.create.as_ref().filter(|create| !create.abandoned);
                    scope.leaving.extend(own.and_then(|create| create.ticket.as_ref()).map(|ticket| ticket.path.clone()));
                }
            }
            Kind::Seat(seat) => {
                scope.destination = seat.start.as_ref().map(|start| Dir::new(&start.cwd));
            }
            Kind::AddFolder | Kind::EditFolders { .. } | Kind::EditWorkspace | Kind::Relocate(_) | Kind::Resume { .. } | Kind::Reconcile(_) | Kind::Start { .. } => {}
        }
        if self.owed {
            if let Some(create) = create::team_made_by(self) {
                scope.teams.insert(create.team.clone());
                scope.leaving.extend(create.ticket.iter().map(|ticket| ticket.path.clone()));
            }
            if let Kind::Fork(fork) = &self.kind {
                scope.panes.insert(fork.pane);
            }
            if let Some(teardown) = self.teardown() {
                scope.leaving.extend(teardown.removals.iter().map(|r| r.path.clone()));
            }
        }
        scope
    }

    /// A Close of a pane, a team or a workspace.
    pub fn closing(&self) -> bool {
        matches!(&self.kind, Kind::Teardown(teardown) if teardown.is_close())
    }
}

impl Reading<'_> {
    /// An operation can take a pane directly or through its team or workspace.
    fn holders_of_pane(&self, pane: &PaneId) -> Vec<OpId> {
        let row = self.state.world.panes.get(pane);
        self.holders(|scope| {
            scope.panes.contains(pane)
                || row.is_some_and(|row| scope.workspace.as_ref() == Some(&row.workspace) || scope.teams.contains(&row.team))
        })
    }

    fn holders_of_team(&self, team: &TeamId) -> Vec<OpId> {
        let workspace = self.state.world.teams.get(team).map(|row| &row.workspace);
        self.holders(|scope| scope.teams.contains(team) || (workspace.is_some() && scope.workspace.as_ref() == workspace))
    }

    pub(super) fn workspace_leaving(&self, workspace: &WorkspaceId) -> bool {
        self.state.forgotten.workspaces.contains(workspace)
            || self.closing(workspace, None).is_some()
    }
}

impl State {
    fn creating_workspace(&self, workspace: &WorkspaceId) -> bool {
        self.ops.values().any(|op| &op.workspace == workspace && matches!(op.kind, Kind::CreateWorkspace))
    }

    fn workspace_claims<'a>(&'a self, workspace: &'a WorkspaceId) -> impl Iterator<Item = (OpId, &'a Op)> {
        self.ops.iter().filter(move |(_, op)| &op.workspace == workspace && !op.scope().is_empty()).map(|(&id, op)| (id, op))
    }

    // A settled Git debt still holds its own objects, including after the
    // workspace is gone. It cannot change the project's membership again.
    // A failed journal write or an unresolved add also sets owed.
    fn holders_of_workspace(&self, workspace: &WorkspaceId) -> Vec<OpId> {
        self.workspace_claims(workspace).filter_map(|(id, op)| {
            if op.left_team() { return None }
            let git_only = op.owed && !self.usage.unknown() && match &op.kind {
                Kind::Fork(fork) => fork.only_git_failed(),
                Kind::Teardown(t) => t.only_git_failed(),
                _ => false,
            };
            if git_only && super::durable(id, op, self.saved) { return None }
            Some(id)
        }).collect()
    }
}

impl Scope {
    pub(super) fn held_folders(self) -> impl Iterator<Item = Dir> {
        self.leaving.into_iter().chain(self.destination)
    }

    fn is_empty(&self) -> bool {
        self.workspace.is_none() && self.teams.is_empty() && self.panes.is_empty() && self.leaving.is_empty() && self.destination.is_none()
    }
}

/// The refusal an exclusive intent meets from the operations already holding
/// its objects: «already closing» when one of them is a Close.
fn conflict(state: &State, holders: &[OpId]) -> Option<Refusal> {
    if holders.is_empty() {
        return None;
    }
    if holders.iter().any(|id| state.ops[id].closing()) {
        Some(Refusal::AlreadyClosing)
    } else {
        Some(Refusal::Busy)
    }
}

/// An archive of the workspace is under way. One over but for what it owes
/// the next launch is not: the workspace is put away, as the deck shows it.
pub fn archiving(state: &State, workspace: &WorkspaceId) -> bool {
    state.ops.values().any(|op| {
        &op.workspace == workspace && matches!(&op.kind, Kind::Teardown(t) if t.kind == model::Teardown::Archive) && !teardown::owed_archive(op)
    })
}

/// Why nothing may be made, landed or launched in this workspace now, if
/// nothing may: where it stands, as the snapshot shows it. What an operation
/// holds is for the exclusive intents it meets; what may start reads where
/// things stand. A workspace with no row is not found, never live.
pub(super) fn workspace_refusal(read: &Reading, workspace: &WorkspaceId) -> Option<Refusal> {
    if read.state.creating_workspace(workspace) {
        return Some(Refusal::Busy);
    }
    let Some(phase) = read.workspace_phase(workspace) else { return Some(Refusal::NotFound) };
    match phase {
        WorkspacePhase::Live => None,
        WorkspacePhase::Closing => Some(Refusal::TargetLeaving),
        WorkspacePhase::Archiving | WorkspacePhase::Archived | WorkspacePhase::Restoring => Some(Refusal::Archived),
    }
}

/// A teardown under way covers this session: it stops it when its steps say so.
pub fn session_in_teardown(state: &State, session: &Session) -> bool {
    state.ops.values().any(|op| matches!(&op.kind, Kind::Teardown(teardown) if teardown.covers(op, session)))
}

pub(super) enum Membership {
    Settled,
    Changing,
    Blocked,
}

/// A teardown waits for earlier landings in its scope. Once one is
/// owed, no more work will settle it in this launch. It still holds
/// its rows, just as it would for a new Close at the door.
pub(super) fn membership(state: &State, before: OpId, workspace: &WorkspaceId, teams: &BTreeSet<TeamId>, whole: bool) -> Membership {
    let mut membership = Membership::Settled;
    for (_, op) in state.ops.range(..before) {
        if &op.workspace != workspace || !create::membership_pending(op, state.saved) {
            continue;
        }
        if !whole && !create::touched_teams(op).iter().any(|team| teams.contains(team)) {
            continue;
        }
        if op.owed {
            return Membership::Blocked;
        }
        membership = Membership::Changing;
    }
    membership
}

fn refuse(fx: &mut Fx, ask: AskId, refusal: Refusal) {
    fx.answer(ask, Answer::refused(refusal));
}

/// The workspace is put away — archived, being archived, or being restored
/// and not back yet: nothing new is made or started in it. The workspace
/// refusal's reading, not a second one.
pub(super) fn put_away(read: &Reading, workspace: &WorkspaceId) -> bool {
    workspace_refusal(read, workspace) == Some(Refusal::Archived)
}

fn team_in(state: &State, workspace: &WorkspaceId, team: &TeamId) -> bool {
    state.world.teams.get(team).is_some_and(|row| &row.workspace == workspace)
}

/// Why an additive operation may not land on `team`, if it may not: where
/// the team and its workspace stand. The snapshot's add-member gate reads
/// the same rule. A team still being made, or waiting for its Retry, takes
/// members: they start once it stands — unless a fork not bound yet makes
/// it. That team is the fork's, taken back whole if the fork is, so it
/// takes nobody else until the fork is bound.
pub(super) fn landing_blocked(read: &Reading, workspace: &WorkspaceId, team: &TeamId) -> Option<Refusal> {
    let state = read.state;
    if !team_in(state, workspace, team) {
        return Some(Refusal::NotFound);
    }
    if let Some(refusal) = workspace_refusal(read, workspace) {
        return Some(refusal);
    }
    if state.ops.values().any(|op| matches!(&op.kind, Kind::ChangeTeamTarget(change) if &change.team == team))
        || create::moving_team(state, team) {
        return Some(Refusal::Busy);
    }
    match read.team_phase(team) {
        None => Some(Refusal::NotFound),
        Some(TeamPhase::Leaving | TeamPhase::TearingDown | TeamPhase::Owed) => Some(Refusal::TargetLeaving),
        Some(TeamPhase::Creating | TeamPhase::Failed | TeamPhase::Live) if create::unbound_fork_makes(state, team) => Some(Refusal::Busy),
        Some(TeamPhase::Creating | TeamPhase::Failed | TeamPhase::Live) => None,
    }
}

/// Why a Retry of `team`'s creation would be refused now, if it would. The
/// snapshot's retry gate reads the same rule.
pub(super) fn retry_blocked(read: &Reading, workspace: &WorkspaceId, team: &TeamId) -> Option<Refusal> {
    let state = read.state;
    if !team_in(state, workspace, team) || !matches!(state.world.teams[team].at, TeamAt::Failed { .. }) {
        return Some(Refusal::NotFound);
    }
    if put_away(read, workspace) {
        return Some(Refusal::Archived);
    }
    if state.usage.unknown() {
        return Some(Refusal::LocationHeld);
    }
    conflict(state, &read.holders_of_team(team))
}

/// The operations holding `team`, split into what a Disband joins — its
/// members' own closes — and what it meets.
fn disband_holders(read: &Reading, team: &TeamId) -> (Vec<OpId>, Vec<OpId>) {
    let state = read.state;
    read
        .holders_of_team(team)
        .into_iter()
        .partition(|id| matches!(&state.ops[id].kind, Kind::Teardown(t) if t.kind == model::Teardown::CloseAgent))
}

/// Why a Disband of `team` would be refused now, if it would. The
/// snapshot's close gate and the Close dialog's preview read the same rule.
pub fn disband_blocked(state: &State, workspace: &WorkspaceId, team: &TeamId) -> Option<Refusal> {
    disband_blocked_in(&Reading::live(state), workspace, team)
}

pub(super) fn disband_blocked_in(read: &Reading, workspace: &WorkspaceId, team: &TeamId) -> Option<Refusal> {
    let state = read.state;
    if !team_in(state, workspace, team) {
        return Some(Refusal::NotFound);
    }
    if state.world.members(team).iter().any(|id| state.usage.holds_pane(id)) {
        return Some(Refusal::LocationHeld);
    }
    close_conflict(state, &disband_holders(read, team).1)
}

/// Why an agent's own close would be refused now, if it would. Its preview
/// reads the same rule.
pub fn close_agent_blocked(state: &State, workspace: &WorkspaceId, pane: &PaneId) -> Option<Refusal> {
    if !state.world.panes.get(pane).is_some_and(|row| &row.workspace == workspace) {
        return Some(Refusal::NotFound);
    }
    if state.usage.holds_pane(pane) {
        return Some(Refusal::LocationHeld);
    }
    close_conflict(state, &Reading::live(state).holders_of_pane(pane))
}

/// The operations holding a workspace, split into what its close joins — a
/// disband or an agent's close under way — and what it meets.
fn close_workspace_holders(state: &State, workspace: &WorkspaceId) -> (Vec<OpId>, Vec<OpId>) {
    state
        .holders_of_workspace(workspace)
        .into_iter()
        .partition(|id| matches!(&state.ops[id].kind, Kind::Teardown(t) if matches!(t.kind, model::Teardown::Disband | model::Teardown::CloseAgent)))
}

/// Why a workspace's close would be refused now, if it would. Its preview
/// reads the same rule.
pub fn close_workspace_blocked(state: &State, workspace: &WorkspaceId) -> Option<Refusal> {
    if state.usage.workspace_unknown(workspace) || state.world.panes_of(workspace).iter().any(|id| state.usage.holds_pane(id)) {
        return Some(Refusal::LocationHeld);
    }
    close_conflict(state, &close_workspace_holders(state, workspace).1)
}

/// Why an archive would be refused now, if it would. Its preview reads the
/// same rule.
pub fn archive_blocked(state: &State, workspace: &WorkspaceId) -> Option<Refusal> {
    if put_away(&Reading::live(state), workspace) {
        return Some(Refusal::Archived);
    }
    conflict(state, &state.holders_of_workspace(workspace))
}

fn id_taken(state: &State, team: &TeamId) -> bool {
    state.world.teams.contains_key(team) || state.forgotten.teams.contains(team)
}

pub fn intent(state: &mut State, ask: AskId, intent: Intent, candidates: Vec<String>, numbers: Vec<u64>, resolved: Option<Dir>, fx: &mut Fx) {
    let mut ids = candidates.into_iter();
    let mut drawn = numbers.into_iter();
    if !state.open() {
        return refuse(fx, ask, Refusal::BarrierUp);
    }
    let workspace = intent.workspace().clone();
    let known = state.world.workspaces.contains_key(&workspace);
    if !known && !matches!(intent, Intent::CreateWorkspace { .. }) {
        return refuse(fx, ask, Refusal::NotFound);
    }
    if state.creating_workspace(&workspace) {
        return refuse(fx, ask, Refusal::Busy);
    }
    if state.usage.blocks(&intent) {
        return refuse(fx, ask, Refusal::LocationHeld);
    }
    if super::edit::blocks(state, &intent) {
        return refuse(fx, ask, Refusal::Busy);
    }
    let journaled = intent.journaled();
    if let Some(path) = intent.placement() {
        let reserved = |at: &Dir| super::managed::reserved(state, at) || create::reserved(state, at);
        if reserved(&path) || resolved.as_ref().is_some_and(reserved) {
            return refuse(fx, ask, Refusal::LocationHeld);
        }
        // A running worker has already taken its immutable set of protected
        // locations. An unresolved new path can no longer join that check.
        if resolved.is_none() && (state.writers.values().any(|w| w.nested.is_some())
            || state.ops.values().filter_map(super::managed::job).any(|job| job.dispatched())
            || create::dispatched(state).next().is_some())
        {
            return refuse(fx, ask, Refusal::Busy);
        }
    }
    match intent {
        Intent::CreateWorkspace { workspace, name, cwd, worktree_base, folders } => {
            if known || state.forgotten.workspaces.contains(&workspace) || state.workspace_claims(&workspace).next().is_some() {
                return refuse(fx, ask, Refusal::Busy);
            }
            let pending = match super::project::plan(state, name, cwd, folders, worktree_base) {
                Ok(pending) => pending,
                Err(reason) => return refuse(fx, ask, reason),
            };
            let id = state.mint_op();
            state.ops.insert(id, Op::new(workspace, ask, false, Kind::InspectProject(pending)));
        }
        Intent::AddFolder { workspace, page, instance, path } => {
            if let Some(reason) = workspace_refusal(&Reading::live(state), &workspace) {
                return refuse(fx, ask, reason);
            }
            let pending = match super::project::add(state, &workspace, page, instance, path, resolved) {
                Ok(pending) => pending,
                Err(reason) => return refuse(fx, ask, reason),
            };
            let id = state.mint_op();
            state.ops.insert(id, Op::new(workspace, ask, false, Kind::InspectProject(pending)));
        }
        Intent::ChangeFolder { plan } => {
            if let Some(reason) = workspace_refusal(&Reading::live(state), &workspace) {
                return refuse(fx, ask, reason);
            }
            let (change, cmd) = match super::project::change(state, plan, ids.next(), resolved) {
                Ok(pair) => pair,
                Err(reason) => return refuse(fx, ask, reason),
            };
            let mut op = Op::new(workspace, ask, false, Kind::EditFolders { checked_page: None, change: Some(change) });
            op.send(cmd);
            let id = state.mint_op();
            state.ops.insert(id, op);
        }
        Intent::DetachFolder { workspace, page, instance, folder_id } => {
            if let Some(reason) = workspace_refusal(&Reading::live(state), &workspace) {
                return refuse(fx, ask, reason);
            }
            let cmd = match super::project::detach(state, &workspace, page, instance, folder_id) {
                Ok(cmd) => cmd,
                Err(reason) => return refuse(fx, ask, reason),
            };
            let mut op = Op::new(workspace, ask, false, Kind::EditFolders { checked_page: None, change: None });
            op.send(cmd);
            let id = state.mint_op();
            state.ops.insert(id, op);
        }
        Intent::EditWorkspace { workspace, page, instance, expected, patch } => {
            if let Some(reason) = workspace_refusal(&Reading::live(state), &workspace) {
                return refuse(fx, ask, reason);
            }
            let edit = super::edit::plan(state, &workspace, page, &instance, &expected, *patch);
            match edit {
                Err(reason) => refuse(fx, ask, reason),
                Ok(target) if target == *expected => {
                    fx.answer(ask, Answer::Accepted { op: state.mint_op(), minted: Minted::default() });
                }
                Ok(target) => {
                    let id = state.mint_op();
                    let mut op = Op::new(workspace.clone(), ask, false, Kind::EditWorkspace);
                    op.send(crate::domain::command::Cmd::ApplyWorkspaceEdit {
                        workspace, instance: Some(instance), expected, target: Box::new(target),
                    });
                    state.ops.insert(id, op);
                }
            }
        }
        Intent::ChangeTeamTarget { workspace, team, site, previous } => {
            let read = Reading::live(state);
            if let Some(reason) = landing_blocked(&read, &workspace, &team)
                .or_else(|| conflict(state, &read.holders_of_team(&team))) {
                return refuse(fx, ask, reason);
            }
            // An earlier additive operation need not hold the team, but can
            // still be preparing a seat against its previous directory.
            if state.ops.values().any(|op| create::membership_pending(op, state.saved)
                && create::touched_teams(op).contains(&team)) {
                return refuse(fx, ask, Refusal::Busy);
            }
            let planned = if matches!(site, Site::New { .. }) {
                create::TeamMove::plan(state, ask, workspace, team, site, previous)
            } else {
                create::TargetChange::plan(state, ask, workspace, team, site)
            };
            match planned {
                Ok(op) => {
                    let id = state.mint_op();
                    state.ops.insert(id, op);
                }
                Err(reason) => refuse(fx, ask, reason),
            }
        }
        Intent::CreateTeam { workspace, team, site, draft, members } => {
            if id_taken(state, &team) {
                return refuse(fx, ask, Refusal::Busy);
            }
            if let Some(refusal) = workspace_refusal(&Reading::live(state), &workspace) {
                return refuse(fx, ask, refusal);
            }
            let seated = members.into_iter().map(|draft| Some(crate::domain::command::Member { pane: state.mint_pane(&mut drawn)?, draft, assignment_uuid: ids.next() }));
            let Some(members) = seated.collect::<Option<Vec<_>>>() else {
                return refuse(fx, ask, Refusal::Busy);
            };
            let mut create = create::Create::new(team, draft, site, members, None, false);
            if let Err(reason) = create.select_target(state, &workspace) {
                return refuse(fx, ask, reason);
            }
            let id = state.mint_op();
            state.ops.insert(id, Op::new(workspace, ask, journaled, Kind::Create(Box::new(create))));
        }
        Intent::Retry { workspace, team } => {
            if let Some(refusal) = retry_blocked(&Reading::live(state), &workspace, &team) {
                return refuse(fx, ask, refusal);
            }
            let TeamAt::Failed { ticket, .. } = state.world.teams[&team].at.clone() else {
                return refuse(fx, ask, Refusal::NotFound);
            };
            let id = state.mint_op();
            let create = create::Create::retry(team, ticket);
            state.ops.insert(id, Op::new(workspace, ask, true, Kind::Create(Box::new(create))));
        }
        Intent::Seat { workspace, team, member } => {
            if let Some(refusal) = landing_blocked(&Reading::live(state), &workspace, &team) {
                return refuse(fx, ask, refusal);
            }
            let Some(pane) = state.mint_pane(&mut drawn) else {
                return refuse(fx, ask, Refusal::Busy);
            };
            let id = state.mint_op();
            state.ops.insert(id, Op::new(workspace, ask, false, Kind::Seat(Seat::new(team, pane, member, None, ids.next()))));
        }
        Intent::Continue { workspace, landing, source, how, member } => {
            if matches!(landing, Landing::NewTeam { site: Site::Checked { .. }, .. }) {
                return refuse(fx, ask, Refusal::Changed);
            }
            if how == Continuation::Resume && state.resume_reserved(&source) {
                return refuse(fx, ask, Refusal::Busy);
            }
            let Some(pane) = state.mint_pane(&mut drawn) else {
                return refuse(fx, ask, Refusal::Busy);
            };
            let id = state.mint_op();
            let read = Reading::live(state);
            let kind = match (how, landing) {
                (Continuation::Resume, Landing::History { team, read: history }) => {
                    if let Some(refusal) = landing_blocked(&read, &workspace, &team) {
                        return refuse(fx, ask, refusal);
                    }
                    let start = match state.resume_start(&workspace, &team, &source, &history) {
                        Ok(start) => start,
                        Err(reason) => return refuse(fx, ask, reason),
                    };
                    let mut seat = Seat::new(team, pane, member, Some(source), ids.next());
                    seat.start = Some(Box::new(start));
                    Kind::Seat(seat)
                }
                (Continuation::Resume, Landing::Team { team }) => {
                    if let Some(refusal) = landing_blocked(&read, &workspace, &team) {
                        return refuse(fx, ask, refusal);
                    }
                    Kind::Seat(Seat::new(team, pane, member, Some(source), ids.next()))
                }
                (Continuation::Resume, Landing::NewTeam { team, site, draft }) => {
                    if id_taken(state, &team) {
                        return refuse(fx, ask, Refusal::Busy);
                    }
                    if let Some(refusal) = workspace_refusal(&read, &workspace) {
                        return refuse(fx, ask, refusal);
                    }
                    let members = vec![crate::domain::command::Member { pane, draft: member, assignment_uuid: ids.next() }];
                    let journaled = matches!(site, Site::New { .. });
                    let create = create::Create::new(team, draft, site, members, Some(source), false);
                    if let Err(reason) = create.check_source(state, &workspace) {
                        return refuse(fx, ask, reason);
                    }
                    state.ops.insert(id, Op::new(workspace, ask, journaled, Kind::Create(Box::new(create))));
                    return;
                }
                (Continuation::Fork, landing) => {
                    let new_team = match &landing {
                        Landing::History { .. } => return refuse(fx, ask, Refusal::Changed),
                        Landing::Team { team } => {
                            if let Some(refusal) = landing_blocked(&read, &workspace, team) {
                                return refuse(fx, ask, refusal);
                            }
                            None
                        }
                        Landing::NewTeam { team, site, draft } => {
                            if id_taken(state, team) {
                                return refuse(fx, ask, Refusal::Busy);
                            }
                            if let Some(refusal) = workspace_refusal(&read, &workspace) {
                                return refuse(fx, ask, refusal);
                            }
                            let create = create::Create::new(team.clone(), draft.clone(), site.clone(), Vec::new(), None, true);
                            if let Err(reason) = create.check_source(state, &workspace) {
                                return refuse(fx, ask, reason);
                            }
                            Some(create)
                        }
                    };
                    let team = match &landing {
                        Landing::Team { team } | Landing::NewTeam { team, .. } | Landing::History { team, .. } => team.clone(),
                    };
                    Kind::Fork(Box::new(create::Fork::new(Some(team), pane, member, source, new_team, ids.next())))
                }
            };
            state.ops.insert(id, Op::new(workspace, ask, journaled, kind));
        }
        Intent::Relocate { workspace, pane, root, role } => {
            let Some(row) = state.world.panes.get(&pane).filter(|row| row.workspace == workspace) else {
                return refuse(fx, ask, Refusal::NotFound);
            };
            // Put away before busy: an archive's hold on the pane would
            // otherwise answer for where the workspace stands.
            let read = Reading::live(state);
            if put_away(&read, &workspace) {
                return refuse(fx, ask, Refusal::Archived);
            }
            if let Some(refusal) = conflict(state, &read.holders_of_pane(&pane)) {
                return refuse(fx, ask, refusal);
            }
            let from = row.team.clone();
            let ws_cwd = state.world.workspaces[&workspace].primary.path.clone();
            let existing_root = state
                .world
                .teams
                .iter()
                .find(|(_, team)| team.workspace == workspace && matches!(&team.at, TeamAt::Attached { cwd, .. } if *cwd == ws_cwd))
                .map(|(id, _)| id.clone());
            // A root's team a move asked before is making yet is the root's
            // team too: made by whichever of them lands first.
            let making = state.ops.values().find_map(|op| match &op.kind {
                Kind::Relocate(relocate) if relocate.new_root && op.ask.is_some() && op.workspace == workspace => Some(relocate.to.clone()),
                _ => None,
            });
            // The root's team it lands on is asked of as any landing; one it
            // would mint, as a Fork onto a new team asks of the workspace.
            let blocked = match (&existing_root, &making) {
                (Some(team), _) => landing_blocked(&read, &workspace, team),
                (None, None) if id_taken(state, &root) => Some(Refusal::Busy),
                (None, _) => workspace_refusal(&read, &workspace),
            };
            if let Some(refusal) = blocked {
                return refuse(fx, ask, refusal);
            }
            let (to, new_root) = match existing_root {
                Some(team) => (team, false),
                None => (making.unwrap_or(root), true),
            };
            let assignment_uuid = if from == to { None } else { ids.next() };
            let relocate = create::Relocate::new(pane, from, to, new_root, role, assignment_uuid);
            let id = state.mint_op();
            state.ops.insert(id, Op::new(workspace, ask, false, Kind::Relocate(relocate)));
        }
        Intent::CloseAgent { workspace, pane, consent } => {
            if let Some(refusal) = close_agent_blocked(state, &workspace, &pane) {
                return refuse(fx, ask, refusal);
            }
            let holders = Reading::live(state).holders_of_pane(&pane);
            // One pane's close holds that pane only: its team goes on, and
            // nothing of it is deleted.
            let consent = queries::close_agent_offer(pane).agreed(consent);
            let teardown = Teardown::new(model::Teardown::CloseAgent, crate::domain::journal::Target::Agent { pane }, Vec::new(), vec![pane], consent);
            open_teardown(state, Some(ask), workspace, teardown, holders, journaled);
        }
        Intent::Disband { workspace, team, consent } => {
            if let Some(refusal) = disband_blocked(state, &workspace, &team) {
                return refuse(fx, ask, refusal);
            }
            // Held to what its dialog showed: a member seated or moved in since
            // is asked about again; what is no longer on offer narrows it.
            let offer = queries::disband_offer(state, &workspace, &team);
            if offer.outgrows(&consent) {
                return refuse(fx, ask, Refusal::Changed);
            }
            let consent = offer.agreed(consent);
            // A member's close under way is joined, not refused.
            let (joinable, blocking) = disband_holders(&Reading::live(state), &team);
            let mut teardown = Teardown::new(model::Teardown::Disband, crate::domain::journal::Target::Team { team: team.clone() }, vec![team], Vec::new(), consent);
            teardown.joined = joinable;
            open_teardown(state, Some(ask), workspace, teardown, blocking, journaled);
        }
        Intent::CloseWorkspace { workspace, consent } => {
            if let Some(refusal) = close_workspace_blocked(state, &workspace) {
                return refuse(fx, ask, refusal);
            }
            let (joinable, blocking) = close_workspace_holders(state, &workspace);
            let offer = queries::close_workspace_offer(state, &workspace);
            if offer.outgrows(&consent) {
                return refuse(fx, ask, Refusal::Changed);
            }
            let consent = offer.agreed(consent);
            let mut teardown = Teardown::new(model::Teardown::CloseWorkspace, crate::domain::journal::Target::Workspace, Vec::new(), Vec::new(), consent);
            teardown.joined = joinable;
            open_teardown(state, Some(ask), workspace, teardown, blocking, journaled);
        }
        Intent::Archive { workspace } => {
            if let Some(refusal) = archive_blocked(state, &workspace) {
                return refuse(fx, ask, refusal);
            }
            let teardown = Teardown::new(model::Teardown::Archive, crate::domain::journal::Target::Workspace, Vec::new(), Vec::new(), model::Consent::default());
            open_teardown(state, Some(ask), workspace, teardown, Vec::new(), journaled);
        }
        Intent::Restore { workspace } => {
            // An archive still under way is busy, not missing: the workspace
            // is marked archived only once it is over. One over but for what
            // it owes is taken over: it ends, its entry with it.
            let (owed, holders): (Vec<OpId>, Vec<OpId>) =
                state.holders_of_workspace(&workspace).into_iter().partition(|holder| teardown::owed_archive(&state.ops[holder]));
            if let Some(refusal) = conflict(state, &holders) {
                return refuse(fx, ask, refusal);
            }
            if !state.world.workspaces[&workspace].archived {
                return refuse(fx, ask, Refusal::NotFound);
            }
            let id = state.mint_op();
            for holder in owed {
                if let Some(taken) = state.ops.get_mut(&holder) {
                    // Owed no more: abandoned, it ends — its entry goes.
                    taken.owed = false;
                    teardown::abandon(taken, id);
                }
            }
            state.ops.insert(id, Op::new(workspace, ask, false, Kind::Restore));
        }
        Intent::Reassign { workspace, pane, assignment } => {
            let mut teardown = Teardown::of_pane(model::Teardown::Restart, pane);
            teardown.assignment = Some(assignment);
            teardown.assignment_uuid = ids.next();
            pause(state, ask, workspace, pane, teardown, fx)
        }
        Intent::Restart { workspace, pane, mode, target } => {
            let read = Reading::live(state);
            if let Some(reason) = PaneCheck::new(&read, &workspace, pane).pause_refusal(model::Teardown::Restart) {
                return refuse(fx, ask, reason);
            }
            let status = start::current_status(&read, pane);
            if status.and_then(|status| start::restart_target(state, pane, status)).as_ref() != Some(&target)
                || mode == model::RestartMode::Resume && !target.can_resume {
                return refuse(fx, ask, Refusal::Busy);
            }
            let mut teardown = Teardown::of_pane(model::Teardown::Restart, pane);
            teardown.restart_mode = mode;
            teardown.restart_target = Some(target);
            pause(state, ask, workspace, pane, teardown, fx)
        }
        Intent::Stop { workspace, instance, pane } => {
            if !state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)).is_some_and(|fact| fact.instance == instance && fact.workspace == workspace) {
                return refuse(fx, ask, Refusal::NotFound);
            }
            let mut teardown = Teardown::of_pane(model::Teardown::Stop, pane);
            teardown.stop_instance = Some(instance);
            pause(state, ask, workspace, pane, teardown, fx)
        }
        Intent::Suspend { workspace, pane } => pause(state, ask, workspace, pane, Teardown::of_pane(model::Teardown::Suspend, pane), fx),
        Intent::Resume { workspace, pane } => {
            let read = Reading::live(state);
            let check = PaneCheck::new(&read, &workspace, pane);
            if let Some(refusal) = check.wake_refusal().or_else(|| (!suspended(state, pane)).then_some(Refusal::NotFound)) {
                return refuse(fx, ask, refusal);
            }
            resume(state, Some(ask), workspace, pane, fx);
        }
        Intent::StartFresh { workspace, pane, run } => {
            if let Some(reason) = PaneCheck::new(&Reading::live(state), &workspace, pane).fresh_refusal() {
                return refuse(fx, ask, reason);
            }
            if let Err(reason) = start::begin_fresh(state, ask, pane, run) {
                refuse(fx, ask, reason);
            }
        }
        Intent::Wake { workspace, pane } => match wake(state, workspace, pane, fx) {
            Ok(op) => fx.answer(ask, Answer::Accepted { op, minted: Minted::default() }),
            Err(why) => refuse(fx, ask, why),
        },
        Intent::ControlTeam { workspace, instance, team, action, named } => {
            if !team_in(state, &workspace, &team) {
                return refuse(fx, ask, Refusal::NotFound);
            }
            let decisions = super::teams::apply(state, &instance, &team, action, named, fx);
            fx.answer(ask, Answer::Members { decisions });
        }
        Intent::RetryPlan { workspace, pane, run, failed_build } => {
            if let Some(refusal) = PaneCheck::new(&Reading::live(state), &workspace, pane).pane_refusal() {
                return refuse(fx, ask, refusal);
            }
            if state.starts.facts.is_none() {
                return refuse(fx, ask, Refusal::NotFound);
            }
            start::retry_plan(state, ask, pane, run, failed_build, fx);
        }
        Intent::DismissOccupied { workspace, pane, run } => {
            if let Some(refusal) = PaneCheck::new(&Reading::live(state), &workspace, pane).pane_refusal() {
                return refuse(fx, ask, refusal);
            }
            start::dismiss_occupied(state, ask, pane, run, fx);
        }
        Intent::RemoveUnheld { workspace, path, tag, discard, selection, folder_id } => {
            // A workspace that is leaving takes nothing new — its close
            // removes what it holds; a removal begun now would outlive it.
            if Reading::live(state).workspace_leaving(&workspace) {
                return refuse(fx, ask, Refusal::TargetLeaving);
            }
            if !state.boot.cleans() || state.sessions_down || teardown::checkout_held(state, &path, None) {
                return refuse(fx, ask, Refusal::Busy);
            }
            let Some(selection) = selection.filter(|key| !key.is_empty()) else {
                return refuse(fx, ask, Refusal::NotFound);
            };
            let Some(folder) = state.world.workspaces[&workspace].folder(folder_id.as_deref()) else {
                return refuse(fx, ask, Refusal::NotFound);
            };
            let unheld = Unheld::new(path, tag, Some(folder.path.clone()), discard, Some(selection), Some(folder.id.clone()));
            let id = state.mint_op();
            state.ops.insert(id, Op::new(workspace, ask, true, Kind::RemoveUnheld(unheld)));
        }
    }
}

/// A pane's actions share the checks, but order refusals differently.
/// A wake reports a conflicting operation before a missing host, a pause
/// reports the host or an existing suspension first.
struct PaneCheck<'a> {
    read: &'a Reading<'a>,
    pane: PaneId,
    target: Option<Refusal>,
    process: Option<Refusal>,
    conflict: Option<Refusal>,
    /// The moves of its team, when nothing else holds the pane. Git can take
    /// long, and the pane's own directory does not depend on it.
    moves: Vec<OpId>,
}

impl<'a> PaneCheck<'a> {
    fn new(read: &'a Reading, workspace: &WorkspaceId, pane: PaneId) -> Self {
        let state = read.state;
        let target = match state.world.panes.get(&pane) {
            Some(row) if &row.workspace == workspace => put_away(read, workspace).then_some(Refusal::Archived),
            _ => Some(Refusal::NotFound),
        };
        let holders = if target.is_none() { read.holders_of_pane(&pane) } else { Vec::new() };
        let conflict = conflict(state, &holders);
        let only_moves = holders.iter().all(|id| matches!(state.ops[id].kind, Kind::MoveTeam(_)));
        Self { read, pane, target, process: process_block(state, pane), conflict, moves: if only_moves { holders } else { Vec::new() } }
    }

    /// The start recorded for the pane is the one it would take, and the
    /// worktree being made does not touch it.
    fn keeps_directory(&self) -> bool {
        let state = self.read.state;
        let Some(start) = state.world.panes.get(&self.pane).and_then(|row| row.start.as_ref()) else { return false };
        state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&self.pane)).is_some_and(|fact| fact.cwd.as_ref() == Some(start))
            && !self.moves.iter().any(|id| matches!(&state.ops[id].kind, Kind::MoveTeam(change) if change.meets(start)))
    }

    fn pane_refusal(&self) -> Option<Refusal> {
        self.target.clone().or_else(|| self.conflict.clone())
    }

    fn wake_refusal(&self) -> Option<Refusal> {
        // Team resume checks each member here too, before clearing a suspension.
        if self.read.state.usage.holds_pane(&self.pane) {
            return Some(Refusal::LocationHeld);
        }
        let conflict = self.conflict.clone().filter(|_| self.moves.is_empty() || !self.keeps_directory());
        self.target.clone().or(conflict).or_else(|| self.process.clone())
    }

    /// A fresh start goes where the team runs, so a move holds it.
    fn fresh_refusal(&self) -> Option<Refusal> {
        self.wake_refusal().or_else(|| self.conflict.clone())
    }

    fn pause_refusal(&self, kind: model::Teardown) -> Option<Refusal> {
        let state = self.read.state;
        if let Some(reason) = self.target.as_ref().or(self.process.as_ref()) {
            return Some(reason.clone());
        }
        if kind == model::Teardown::Suspend && suspended(state, self.pane) {
            return Some(if resume_of(state, self.pane).is_some() { Refusal::Busy } else { Refusal::NotFound });
        }
        let stays_down = matches!(kind, model::Teardown::Stop | model::Teardown::Suspend);
        self.conflict.clone().filter(|_| self.moves.is_empty() || !stays_down)
    }
}

/// No launch or replacement can proceed until the host accounts for
/// the old process. A close can still take ownership and await its exit.
fn process_block(state: &State, pane: PaneId) -> Option<Refusal> {
    if state.sessions_down {
        return Some(Refusal::SessionsDown);
    }
    super::launch::unconfirmed(state, pane).then_some(Refusal::Busy)
}

/// Why a wake of the pane by name would be refused now, if it would — past
/// the barrier: the intent's own rules, so the page's offer of it and its
/// answer cannot disagree.
fn wake_blocked(check: &PaneCheck, status: Option<start::AgentLifecycle>) -> Option<Refusal> {
    let state = check.read.state;
    let pane = check.pane;
    if let Some(refusal) = check.wake_refusal() {
        return Some(refusal);
    }
    // Joined: taken.
    if joined(state, pane).is_some() {
        return None;
    }
    // Resumed: taken, unless no installed plugin could start it — once the
    // catalog says so; before, its start waits for the catalog.
    if suspended(state, pane) {
        let facts = state.starts.facts.as_ref();
        let unavailable = facts.is_some_and(|facts| facts.catalog_ready && facts.panes.get(&pane).is_some_and(|fact| !fact.available));
        return unavailable.then_some(Refusal::AgentUnavailable);
    }
    // The older protocol: the page wakes what is not suspended itself.
    if state.starts.facts.is_none() {
        return Some(Refusal::NotFound);
    }
    start::woken(check.read, pane, status).err()
}

/// A single and a grouped wake both join any existing request.
pub(super) fn wake(state: &mut State, workspace: WorkspaceId, pane: PaneId, fx: &mut Fx) -> Result<OpId, Refusal> {
    if let Some(refusal) = wake_blocked(&PaneCheck::new(&Reading::live(state), &workspace, pane), None) {
        return Err(refusal);
    }
    if let Some(op) = joined(state, pane) {
        return Ok(op);
    }
    if suspended(state, pane) {
        let id = resume(state, None, workspace, pane, fx);
        start::resuming(state, pane, RunId(id));
        Ok(id)
    } else {
        start::wake(state, pane)
    }
}

fn suspended(state: &State, pane: PaneId) -> bool {
    state.world.panes.get(&pane).is_some_and(|row| row.suspended)
}

/// What a wake by name joins, by the id its ask is told: a resume of the
/// suspended pane under way, or — of one not suspended — a start the person
/// asked for already.
pub(super) fn joined(state: &State, pane: PaneId) -> Option<OpId> {
    if suspended(state, pane) {
        resume_of(state, pane)
    } else {
        start::asked(state, pane)
    }
}

/// The resume of `pane` under way.
fn resume_of(state: &State, pane: PaneId) -> Option<OpId> {
    state.ops.iter().find(|(_, op)| matches!(op.kind, Kind::Resume { pane: of } if of == pane)).map(|(&id, _)| id)
}

/// A suspended pane brought back: its marker cleared, the world following
/// once that is on disk. An ask is answered at once, by the resume's id.
fn resume(state: &mut State, ask: Option<AskId>, workspace: WorkspaceId, pane: PaneId, fx: &mut Fx) -> OpId {
    let id = state.mint_op();
    let mut op = Op { workspace: workspace.clone(), ask, book: None, sent: Vec::new(), kind: Kind::Resume { pane }, owed: false };
    op.send(crate::domain::command::Cmd::ClearSuspended { workspace, pane });
    answer_op(&mut op, fx, Answer::Accepted { op: id, minted: Minted::default() });
    state.ops.insert(id, op);
    id
}

/// The pane the start fresh `by` moved rises again by that same ask — the
/// person's — unless it was taken down, or asked down, since: a suspended
/// one resumed — by the resume of it under way, if one is — unless no
/// installed plugin could start it; any other one owed its start, the move
/// its attempt. Its start reads the facts that show the move, at
/// `revision`.
pub(super) fn wake_moved(state: &mut State, workspace: &WorkspaceId, relocate: &create::Relocate, by: OpId, revision: Option<crate::domain::command::Revision>, fx: &mut Fx) {
    let pane = relocate.pane;
    // Outrun, it leaves the pane as the later ask has it — a hold of its own
    // included.
    if relocate.outrun || !start::rises_moved(state, pane) {
        return;
    }
    let resume = if suspended(state, pane) {
        Some(match resume_of(state, pane) {
            Some(id) => id,
            None if wake_blocked(&PaneCheck::new(&Reading::live(state), workspace, pane), None).is_some() => return,
            None => resume(state, None, workspace.clone(), pane, fx),
        })
    } else {
        None
    };
    start::relocated(state, pane, resume.map(RunId), by, revision);
}

/// The process controls for the same pane as its status. Close has a
/// separate preview because it also offers disband for the last member.
pub(super) fn pane_actions(read: &Reading, pane: PaneId, status: start::AgentLifecycle) -> start::PaneActions {
    let state = read.state;
    let owner = state.world.panes.get(&pane).filter(|row| state.open() && state.world.workspaces.contains_key(&row.workspace));
    let check = owner.map(|row| PaneCheck::new(read, &row.workspace, pane));
    let block = match &check {
        Some(check) => suspend_block(check, Some(status)),
        None => Some(start::SuspendBlock::Busy),
    };
    start::PaneActions {
        can_wake: check.as_ref().is_some_and(|check| wake_blocked(check, Some(status)).is_none()),
        restart: check.filter(|check| check.pause_refusal(model::Teardown::Restart).is_none())
            .and_then(|_| start::restart_target(state, pane, status)),
        can_stop: stop_allowed(status, block) && owner.is_some_and(|row| {
            state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)).is_some_and(|fact| fact.workspace == row.workspace)
        }),
        suspend_block: block,
    }
}

// Stop shares Suspend's process checks, but cannot take a relocation
// that has not yet reached Starting.
fn stop_allowed(status: start::AgentLifecycle, block: Option<start::SuspendBlock>) -> bool {
    block.is_none() && matches!(status, start::AgentLifecycle::Starting | start::AgentLifecycle::Running)
}

/// A stop, restart or suspend: the pane's exact session stopped quickly, its
/// launch state retired; a suspend also marks the pane.
fn pause(state: &mut State, ask: AskId, workspace: WorkspaceId, pane: PaneId, teardown: Teardown, fx: &mut Fx) {
    let read = Reading::live(state);
    let check = PaneCheck::new(&read, &workspace, pane);
    let refusal = check.pause_refusal(teardown.kind).or_else(|| {
        if !matches!(teardown.kind, model::Teardown::Suspend | model::Teardown::Stop) {
            return None;
        }
        let status = start::current_status(&read, pane);
        let block = suspend_block(&check, status);
        if teardown.kind == model::Teardown::Stop {
            return (!status.is_some_and(|status| stop_allowed(status, block))).then_some(Refusal::CannotStop);
        }
        block.map(|why| match why {
            start::SuspendBlock::Provisioning => Refusal::Provisioning,
            start::SuspendBlock::InFlight | start::SuspendBlock::Busy => Refusal::Busy,
            start::SuspendBlock::Remote | start::SuspendBlock::Stopped => Refusal::CannotSuspend,
        })
    });
    match refusal {
        Some(refusal) => refuse(fx, ask, refusal),
        None => begin_pause(state, Some(ask), workspace, pane, teardown),
    }
}

pub(super) fn suspend_member(state: &mut State, workspace: WorkspaceId, pane: PaneId) {
    begin_pause(state, None, workspace, pane, Teardown::of_pane(model::Teardown::Suspend, pane));
}

fn begin_pause(state: &mut State, ask: Option<AskId>, workspace: WorkspaceId, pane: PaneId, teardown: Teardown) {
    open_teardown(state, ask, workspace, teardown, Vec::new(), false);
    // Asked down, or anew, after a start fresh: its move brings it up no more.
    for op in state.ops.values_mut() {
        if let Kind::Relocate(relocate) = &mut op.kind {
            relocate.outrun |= relocate.pane == pane;
        }
    }
}

/// Only an explicit Suspend needs a live process or a cancellable start.
/// Restoring the previous marker after a failed wake is a separate operation.
fn suspend_block(check: &PaneCheck, status: Option<start::AgentLifecycle>) -> Option<start::SuspendBlock> {
    use start::{AgentLifecycle, SuspendBlock};
    let state = check.read.state;
    let pane = check.pane;
    let Some(world) = state.world.panes.get(&pane) else { return Some(SuspendBlock::Busy) };
    if matches!(status, Some(AgentLifecycle::Suspending)) {
        return Some(SuspendBlock::InFlight);
    }
    if world.suspended {
        return Some(if resume_of(state, pane).is_some() { SuspendBlock::Busy } else { SuspendBlock::Stopped });
    }
    if world.remote || state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)).is_some_and(|fact| fact.remote) {
        return Some(SuspendBlock::Remote);
    }
    if matches!(check.read.team_phase(&world.team), Some(TeamPhase::Creating | TeamPhase::Failed)) {
        return Some(SuspendBlock::Provisioning);
    }
    if !state.open() || check.pause_refusal(model::Teardown::Suspend).is_some() {
        return Some(SuspendBlock::Busy);
    }
    if state.ops.values().any(|op| matches!(&op.kind, Kind::Fork(fork) if fork.pane == pane && fork.stage != create::ForkStage::Finishing)) {
        return Some(SuspendBlock::Busy);
    }
    // With the legacy handshake the page owns starts. After the handshake
    // switches to machine-owned starts, a missing view grants no permission.
    let Some(status) = status else { return state.starts.facts.is_some().then_some(SuspendBlock::Busy) };
    match status {
        AgentLifecycle::Running | AgentLifecycle::Starting => None,
        // The page may still show the missing directory a Start Fresh
        // is moving the pane out of.
        AgentLifecycle::WorktreeMissing if state.ops.values().any(|op| {
            matches!(&op.kind, Kind::Relocate(moving) if moving.pane == pane && !moving.outrun)
        }) => None,
        _ => Some(SuspendBlock::Stopped),
    }
}

/// A pane whose wake from a suspension failed, suspended again as it was —
/// by the machine, for its start: refused as a person's suspend would be.
pub fn put_back(state: &mut State, workspace: WorkspaceId, pane: PaneId) -> Option<Refusal> {
    let refusal = PaneCheck::new(&Reading::live(state), &workspace, pane).pause_refusal(model::Teardown::Suspend);
    if refusal.is_none() {
        let mut teardown = Teardown::of_pane(model::Teardown::Suspend, pane);
        teardown.put_back = true;
        open_teardown(state, None, workspace, teardown, Vec::new(), false);
    }
    refusal
}

/// What a new Close meets: a Close of the same objects; anything exclusive
/// but a creation or an archive, which a Close takes over.
fn close_conflict(state: &State, holders: &[OpId]) -> Option<Refusal> {
    let blocking: Vec<OpId> = holders.iter().copied().filter(|id| !teardown::taken_over_by_close(&state.ops[id])).collect();
    conflict(state, &blocking)
}

fn open_teardown(state: &mut State, ask: Option<AskId>, workspace: WorkspaceId, teardown: Teardown, holders: Vec<OpId>, journaled: bool) {
    let id = state.mint_op();
    let mut op = Op { workspace, ask, book: journaled.then(super::Book::default), sent: Vec::new(), kind: Kind::Teardown(Box::new(teardown)), owed: false };
    // A creation or an archive the Close takes over stops where it is; the
    // launches it took to the start boundary are the Close's to wait for.
    let State { ops, attempts, .. } = &mut *state;
    for holder in holders {
        let Some(taken) = ops.get_mut(&holder) else { continue };
        teardown::abandon(taken, id);
        if let (Some(from), Some(to)) = (taken.boundary_mut(), op.boundary_mut()) {
            to.inherit(attempts, id, from);
        }
    }
    if let Kind::Teardown(teardown) = &mut op.kind {
        teardown.capture(&state.world, &op.workspace);
    }
    state.ops.insert(id, op);
}
