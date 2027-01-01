//! Launches: permits, admission and the sessions the sessions machine reports.
//!
//! A permit names one owner and one target. Admission is one step of the
//! machine just before the spawn: it spends the permit into an attempt, so
//! one permit never starts two processes. A permit expires by its timer's
//! revocation in the queue, not by the clock: an admission handled before the
//! revocation stands, and the attempt it makes is under the start boundary
//! and under Close like any other.

use super::snapshot::{PanePhase, Reading, TeamPhase};
use super::{capture, create, Effect, Event, Fx, Kind, State, Timer, PERMIT_LIFE};
use crate::domain::command::{Cmd, Pass, Revision};
use crate::domain::dir::Dir;
use crate::domain::ids::{AskId, AttemptId, CommandId, OpId, PaneId, PermitId, TeamId, WorkspaceId};
use crate::domain::model::{Answer, Refusal};
use keepdeck_fsm::Owed;
use keepdeck_lifecycle_api::SessionId;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Who a launch is for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum LaunchOwner {
    Pane { pane: PaneId },
    /// A plugin's own process, through the SDK: no pane.
    Plugin { plugin: String, workspace: WorkspaceId },
    /// A pane on a remote endpoint: no folder of ours.
    Remote { pane: PaneId },
}

/// Who owns a session, as the sessions machine records it.
pub type SessionOwner = LaunchOwner;

impl LaunchOwner {
    pub fn pane(&self) -> Option<PaneId> {
        match self {
            LaunchOwner::Pane { pane } | LaunchOwner::Remote { pane } => Some(*pane),
            LaunchOwner::Plugin { .. } => None,
        }
    }
}

/// A lease asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum LeaseAsk {
    /// Permission to launch `owner` in `dir` (none for a remote pane).
    Launch { workspace: WorkspaceId, owner: LaunchOwner, dir: Option<Dir> },
    /// Permission to launch `plugin`'s process in `dir` as the project's own.
    /// It never stands in for a launch that names no place: without the place
    /// there is no launch.
    Project { workspace: WorkspaceId, plugin: String, place: LaunchPlace, dir: Dir },
    /// Permission to plant into `dir`, a folder a Close might delete.
    Arm { workspace: WorkspaceId, dir: Dir },
}

/// What a project's process is started in: one attachment of one directory,
/// as the page showed it. The same path attached again is another place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct LaunchPlace {
    /// The workspace's lifetime on the page.
    pub instance: String,
    pub at: PlaceAt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum PlaceAt {
    Folder { id: String, assigned_at: Revision },
    Team { id: TeamId, assigned_at: Revision },
    /// Where a pane stayed when its team moved on.
    Pane { id: PaneId },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permit {
    pub workspace: WorkspaceId,
    /// None for a native directory writer.
    pub owner: Option<LaunchOwner>,
    pub dir: Option<Dir>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<String>,
    /// Captured at writer admission. An edit can change the live mapping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<Dir>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nested: Option<Dir>,
    /// The checkout itself may have been opened through an alias.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nested_resolved: Option<Dir>,
    /// The project folder a linked checkout is written through. The project
    /// keeps it until the writer is done, as it keeps a written folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through: Option<String>,
    /// Checked again when the permit is spent: the folder can be detached
    /// in between.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<LaunchPlace>,
}

impl Permit {
    pub(super) fn nested_dirs(&self) -> impl Iterator<Item = &Dir> {
        self.nested.iter().chain(&self.nested_resolved)
    }
}

/// An admitted launch, until its session shows up or the door says it did
/// not start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub workspace: WorkspaceId,
    pub owner: LaunchOwner,
    pub dir: Option<Dir>,
    /// The Close that took it over at the start boundary.
    pub by: Option<OpId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionState {
    Live,
    Unconfirmed,
    Ended,
}

/// A session of this launch, as the sessions machine reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub owner: SessionOwner,
    pub workspace: Option<WorkspaceId>,
    pub dir: Option<Dir>,
    pub attempt: Option<AttemptId>,
    pub state: SessionState,
}

impl Session {
    pub fn ended(&self) -> bool {
        self.state == SessionState::Ended
    }

    pub fn unconfirm(&mut self) {
        if self.state == SessionState::Live {
            self.state = SessionState::Unconfirmed;
        }
    }
}

/// Exact ownership of the pane, including any unconfirmed sessions.
/// The index drops an id only on a confirmed exit and has no empty sets.
pub(super) fn sessions_match(state: &State, pane: PaneId, expected: Option<SessionId>) -> bool {
    match state.sessions.on(pane) {
        None => expected.is_none(),
        Some(ids) => ids.len() == 1 && ids.first().copied() == expected,
    }
}

pub(super) fn unconfirmed(state: &State, pane: PaneId) -> bool {
    state.sessions.on(pane).is_some_and(|ids| ids.iter().any(|id| state.sessions[id].state == SessionState::Unconfirmed))
}

fn refused(fx: &mut Fx, ask: AskId, refusal: Refusal) {
    fx.answer(ask, Answer::refused(refusal));
}

/// Why a launch or a planting may not go to this target now, if it may not:
/// where its workspace, its team and its pane stand, as the snapshot shows
/// them. Two things have no phase and are read otherwise: a folder, by the
/// hold of the operation removing it; and a pane with no row yet, by the
/// team its operation brings it in on.
fn blocked(read: &Reading, workspace: &WorkspaceId, owner: Option<&LaunchOwner>, dir: Option<&Dir>) -> Option<Refusal> {
    let state = read.state;
    if !state.open() {
        return Some(Refusal::BarrierUp);
    }
    if owner.is_some() && state.sessions_down {
        return Some(Refusal::SessionsDown);
    }
    if let Some(refusal) = capture::workspace_refusal(read, workspace) {
        return Some(refusal);
    }
    if dir.is_some_and(|dir| read.folder_leaving(dir) || super::managed::reserved(state, dir)) {
        return Some(Refusal::TargetLeaving);
    }
    if matches!(owner, Some(LaunchOwner::Plugin { workspace: own, .. }) if own != workspace) {
        return Some(Refusal::NotFound);
    }
    owner.and_then(LaunchOwner::pane).and_then(|pane| pane_blocked(read, &pane))
        .or_else(|| dir.filter(|path| create::reserved(state, path)).map(|_| Refusal::TargetLeaving))
}

/// Why this pane may not start now, if it may not: it starts only on a team
/// that stands, and only while no teardown is taking it down.
fn pane_blocked(read: &Reading, pane: &PaneId) -> Option<Refusal> {
    let state = read.state;
    if state.usage.holds_pane(pane) {
        return Some(Refusal::LocationHeld);
    }
    let Some(row) = state.world.panes.get(pane) else { return unseen_blocked(read, pane) };
    if let Some(refusal) = team_blocked(read, &row.team) {
        return Some(refusal);
    }
    match read.pane_phase(pane)? {
        // A suspended pane is at rest: no operation has it.
        PanePhase::Live | PanePhase::Suspended => None,
        PanePhase::Leaving | PanePhase::Restarting | PanePhase::Stopping | PanePhase::Suspending => Some(Refusal::TargetLeaving),
    }
}

/// Why a pane on `team` may not start: where the team stands.
fn team_blocked(read: &Reading, team: &TeamId) -> Option<Refusal> {
    match read.team_phase(team) {
        Some(TeamPhase::Live) => None,
        // Its checkout is still being made: there is no folder to start in.
        Some(TeamPhase::Creating) => Some(Refusal::Busy),
        Some(TeamPhase::Failed) | None => Some(Refusal::NotFound),
        Some(TeamPhase::Leaving | TeamPhase::TearingDown | TeamPhase::Owed) => Some(Refusal::TargetLeaving),
    }
}

/// A pane the machine has no row for yet. The page asks the moment it
/// applies the pane's addition, before it reports it — a continued pane has
/// its plan by then — so the lease comes before the row and the admission
/// after. Judged by the team the operation bringing it in lands it on, the
/// two read the same. A team attaching to a verified directory must save
/// the entire seat before any of its panes can launch.
fn unseen_blocked(read: &Reading, pane: &PaneId) -> Option<Refusal> {
    let state = read.state;
    if state.forgotten.panes.contains(pane) {
        return Some(Refusal::TargetLeaving);
    }
    let Some((team, creation)) = state.ops.values().find_map(|op| create::brings_in(op, *pane)) else {
        return Some(Refusal::NotFound);
    };
    if state.world.teams.contains_key(team) {
        return team_blocked(read, team);
    }
    match creation {
        // Taken over by a Close, it adds no team. Only a Close of the
        // workspace can take a creation over before its team is added, and
        // the workspace's own reading refuses first; this says it too.
        Some(create) if create.abandoned => Some(Refusal::TargetLeaving),
        Some(create) if !create.worktree() && create.selection.is_none() => None,
        Some(_) => Some(Refusal::Busy),
        None => Some(Refusal::NotFound),
    }
}

/// A pane has one session at a time: while its last one is still alive —
/// stopping, too — or a launch of it is admitted, no second launch is let
/// in. A restart waits for a confirmed exit even after a stop timeout.
/// Read at the lease and again at the admission.
pub(super) fn pane_busy(state: &State, owner: &LaunchOwner) -> bool {
    let Some(pane) = owner.pane() else { return false };
    state.sessions.on(pane).is_some() || state.attempts.values().any(|attempt| attempt.owner.pane() == Some(pane))
}

/// Why a lease for this target would be refused now, if it would: where
/// the target stands, and — for a launch — the one session its pane may
/// have at a time.
pub(super) fn lease_refusal(read: &Reading, workspace: &WorkspaceId, owner: Option<&LaunchOwner>, dir: Option<&Dir>) -> Option<Refusal> {
    let state = read.state;
    if let Some(refusal) = blocked(read, workspace, owner, dir) {
        return Some(refusal);
    }
    owner.is_some_and(|owner| pane_busy(state, owner)).then_some(Refusal::Busy)
}

/// Why nothing starts at this place now, if it may not. The page names the
/// attachment, and the machine has to hold that very one at that path.
fn place_refusal(state: &State, workspace: &WorkspaceId, place: &LaunchPlace, dir: &Dir) -> Option<Refusal> {
    let Some(facts) = &state.starts.facts else { return Some(Refusal::NotFound) };
    let Some(fact) = facts.workspaces.get(workspace).filter(|fact| fact.instance == place.instance) else {
        return Some(Refusal::NotFound);
    };
    let here = |cwd: &str| super::roots::matches_directory(cwd, dir);
    let live = state.live_roots().0.get(workspace).filter(|live| live.instance == place.instance);
    let (named, held) = match &place.at {
        PlaceAt::Folder { id, assigned_at } => (
            fact.folders.get(id).is_some_and(|at| at.assigned_at == *assigned_at && here(&at.cwd)),
            live.and_then(|live| live.folders.get(id)).is_some_and(|at| here(&at.cwd)),
        ),
        PlaceAt::Team { id, assigned_at } => (
            fact.teams.get(id).is_some_and(|at| at.assigned_at == *assigned_at && here(&at.cwd)),
            live.and_then(|live| live.teams.get(id)).is_some_and(|at| here(&at.cwd)),
        ),
        PlaceAt::Pane { id } => {
            let pane = facts.panes.get(id).filter(|pane| &pane.workspace == workspace && pane.instance == place.instance);
            (
                pane.is_some_and(|pane| pane.cwd.as_ref() == Some(dir)),
                live.is_some() && pane.is_some_and(|pane| super::start::placed_in(state, *id, pane) == Some(dir))
                    && Reading::live(state).pane_phase(id) != Some(PanePhase::Leaving),
            )
        }
    };
    match (named, held) {
        (true, true) => None,
        // Not saved yet, or being detached.
        (true, false) => Some(Refusal::Busy),
        (false, _) => Some(Refusal::NotFound),
    }
}

fn mint_permit(state: &mut State) -> PermitId {
    let (n, next) = state.next.permit.next();
    state.next.permit = next;
    PermitId(n)
}

/// A permit for the lease, if its target may be let in now.
pub(super) fn try_lease(state: &mut State, lease: LeaseAsk) -> Result<PermitId, Refusal> {
    let (workspace, owner, dir, place) = match lease {
        LeaseAsk::Launch { workspace, owner, dir } => (workspace, Some(owner), dir, None),
        LeaseAsk::Project { workspace, plugin, place, dir } => {
            let owner = LaunchOwner::Plugin { plugin, workspace: workspace.clone() };
            (workspace, Some(owner), Some(dir), Some(place))
        }
        LeaseAsk::Arm { workspace, dir } => (workspace, None, Some(dir), None),
    };
    if let Some(refusal) = lease_refusal(&Reading::live(state), &workspace, owner.as_ref(), dir.as_ref()) {
        return Err(refusal);
    }
    if let Some(refusal) = place.as_ref().zip(dir.as_ref()).and_then(|(place, dir)| place_refusal(state, &workspace, place, dir)) {
        return Err(refusal);
    }
    let permit = mint_permit(state);
    state.permits.insert(permit, Permit { workspace, owner, dir, branches: vec![], space: None, nested: None, nested_resolved: None, through: None, place });
    Ok(permit)
}

/// A lease asked at the door. A pane the machine brings up is let in by its
/// own start: a lease asked for it from outside would go around it.
pub fn lease(state: &mut State, ask: AskId, lease: LeaseAsk, fx: &mut Fx) {
    if state.starts.facts.is_some() && matches!(&lease, LeaseAsk::Launch { owner, .. } if owner.pane().is_some()) {
        return refused(fx, ask, Refusal::Busy);
    }
    match try_lease(state, lease) {
        Ok(permit) => fx.answer(ask, Answer::Leased { permit }),
        Err(refusal) => refused(fx, ask, refusal),
    }
}

/// A permit given back unspent — by its holder, by its timer, or by the
/// start that held it.
pub(super) fn release(state: &mut State, permit: PermitId) {
    state.permits.remove(&permit);
}

/// The command still owns this pane in this folder. A continuation builds
/// before it has a seat, so its files are delivered on its first measure,
/// when the machine can check the landing just like an ordinary build.
fn may_plant(state: &State, command: CommandId, workspace: &WorkspaceId, dir: &Dir) -> bool {
    let Some(sent) = state.ops.get(&command.op).and_then(|op| op.sent.get(command.index as usize)) else { return false };
    if sent.answered() {
        return false;
    }
    let (target, plan) = match &sent.cmd {
        Cmd::PreparePlan { target, cwd, .. } if cwd == dir => (target, None),
        Cmd::Measure { target, plan, pass: Pass::Before, .. } => (target, Some(*plan)),
        _ => return false,
    };
    let pane = target.pane;
    let Some(row) = state.starts.rows.get(&pane) else { return false };
    let Some(fact) = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)) else { return false };
    row.step == Some(command.op)
        && row.target.as_ref() == Some(target)
        && &target.workspace == workspace
        && super::start::owns_target(state, target, row, fact)
        && !super::start::moving(state, pane)
        && !fact.remote
        && fact.cwd.as_ref() == Some(dir)
        && plan.is_none_or(|plan| fact.plan == Some(plan))
        && Reading::live(state).pane_phase(&pane) == Some(PanePhase::Live)
        && team_blocked(&Reading::live(state), &fact.team).is_none()
}

/// Spend once. Neither an expired lease nor a late page release can let a
/// checkout go while its writer is still in the filesystem.
pub fn begin_arm(state: &mut State, ask: AskId, permit: PermitId, command: CommandId, workspace: WorkspaceId, dir: Dir, fx: &mut Fx) {
    let Some(given) = state.permits.get(&permit) else { return refused(fx, ask, Refusal::NotFound) };
    if given.owner.is_some() || given.workspace != workspace || given.dir.as_ref() != Some(&dir) {
        return refused(fx, ask, Refusal::NotFound);
    }
    let given = state.permits.remove(&permit).expect("the planting permit");
    if let Some(reason) = blocked(&Reading::live(state), &workspace, None, Some(&dir)) {
        return refused(fx, ask, reason);
    }
    if !may_plant(state, command, &workspace, &dir) {
        return refused(fx, ask, Refusal::TargetLeaving);
    }
    let teams = state.world.teams.values().filter(|team| team.workspace == workspace && team.at.folder() == Some(&dir));
    let space = state.world.workspaces.get(&workspace).and_then(|row| row.folder_at(&dir)).and_then(|folder| folder.common.clone())
        .or_else(|| teams.filter_map(|team| team.common.clone()).next());
    state.writers.insert(permit, Permit { space, ..given });
    fx.answer(ask, Answer::Leased { permit });
}

pub(super) struct Assignment {
    pub team: Option<TeamId>,
    pub folder_id: Option<String>,
    pub generation: u64,
    /// The linked checkout found in the directory, under the locks.
    pub registration: Option<crate::domain::doors::LinkedKey>,
    /// A linked checkout reached through the folder, and what is written.
    pub linked: Option<Dir>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WriteTarget {
    Root(keepdeck_lifecycle_api::BranchClaim),
    Nested { relative: String, resolved: Option<Dir> },
}

/// Admission and the hold are one step. The lifecycle's own directory is
/// the one teardown must wait for, even after it stops publishing the root.
pub(super) fn begin_root_write(state: &mut State, ask: AskId, workspace: WorkspaceId, assignment: Assignment, target: WriteTarget, fx: &mut Fx) {
    let Assignment { team, folder_id, generation, registration, linked } = assignment;
    let root = state.live_roots().0.get(&workspace).and_then(|ws| match &linked {
        Some(_) => ws.linked_source(folder_id.as_deref()?),
        None => ws.git_directory(team.as_ref(), folder_id.as_deref()),
    });
    let Some(root) = root else { return refused(fx, ask, Refusal::Busy) };
    if root.generation != generation {
        return refused(fx, ask, Refusal::TargetLeaving);
    }
    let root = Dir::new(&root.cwd);
    let source = match create::write_source(state, &workspace, team.as_ref(), &root, registration.as_ref()) {
        Ok(source) => source,
        Err(refusal) => return refused(fx, ask, refusal),
    };
    let through = folder_id.filter(|_| linked.is_some());
    let dir = match linked {
        // No live root answers for this directory: ask who is taking it.
        Some(dir) if Reading::live(state).folder_leaving(&dir) || create::reserved(state, &dir) => {
            return refused(fx, ask, Refusal::Busy);
        }
        Some(dir) => dir,
        None => root,
    };
    if super::managed::reserved(state, &dir) || super::managed::writing(state, source)
        || state.ops.values().any(|op| matches!(&op.kind, Kind::ChangeTeamTarget(change)
            if change.granted().is_some_and(|target| target.holds_write(&dir))))
    {
        return refused(fx, ask, Refusal::Busy);
    }
    let (claim, nested, nested_resolved, protected) = match target {
        WriteTarget::Root(claim) => (claim, None, None, Vec::new()),
        WriteTarget::Nested { relative, resolved } => {
            if state.usage.unknown() {
                return refused(fx, ask, Refusal::LocationHeld);
            }
            if relative.trim() != relative || relative.split('/').any(|p| matches!(p, "" | "." | "..") || p.eq_ignore_ascii_case(".git")) {
                return refused(fx, ask, Refusal::LocationHeld);
            }
            let child = Dir::new(&format!("{}/{}", dir.as_str().trim_end_matches('/'), relative));
            let held = super::managed::protected(state, None);
            if held.iter().any(|at| child.contains(at) || resolved.as_ref().is_some_and(|dir| dir.contains(at))) {
                return refused(fx, ask, Refusal::Busy);
            }
            (Default::default(), Some(child), resolved, held.into_iter().collect())
        }
    };
    let mut attachment = None;
    if claim.changes_attachment || claim.updates_tip {
        for (id, row) in &state.world.teams {
            let crate::domain::world::TeamAt::Attached { cwd, branch: Some(branch) } = &row.at else { continue };
            if cwd != &dir {
                continue;
            }
            if claim.changes_attachment || team.as_ref() != Some(id) || row.workspace != workspace
                || claim.names.as_slice() != std::slice::from_ref(branch)
            {
                return refused(fx, ask, Refusal::LocationHeld);
            }
            attachment = Some(id);
        }
    }
    if !claim.names.is_empty() {
        if source.is_none() { return refused(fx, ask, Refusal::LocationHeld) }
        let held = create::held_except(state, source, attachment);
        if held.reading {
            return refused(fx, ask, Refusal::Busy);
        }
        if claim.names.iter().any(|name| held.holds_branch(name)) {
            return refused(fx, ask, Refusal::LocationHeld);
        }
    }
    let space = source.and_then(|folder| folder.common.clone());
    let permit = mint_permit(state);
    let answer = if nested.is_some() {
        Answer::NestedLease { permit, protected }
    } else {
        Answer::Leased { permit }
    };
    state.writers.insert(permit, Permit { workspace, owner: None, dir: Some(dir), branches: claim.names, space, nested, nested_resolved, through, place: None });
    fx.answer(ask, answer);
}

/// The PTY runs locally even for a remote agent. Check its client's
/// directory, but keep the remote session free of local checkout claims.
/// The old door without start facts may omit a remote client's folder.
fn in_place(state: &State, workspace: &WorkspaceId, owner: &LaunchOwner, cwd: Option<&Dir>) -> bool {
    let Some(pane) = owner.pane() else { return true };
    if let Some(facts) = &state.starts.facts {
        // can_admit checks the command and this placement against the deck.
        return facts.panes.get(&pane).is_some_and(|fact| fact.cwd.as_ref() == cwd);
    }
    let Some(row) = state.world.panes.get(&pane) else { return false };
    let Some(team) = state.world.teams.get(&row.team) else { return false };
    let remote = matches!(owner, LaunchOwner::Remote { .. });
    &row.workspace == workspace && &team.workspace == workspace && row.remote == remote
        && ((remote && cwd.is_none())
            || cwd.is_some() && row.start.as_ref() == cwd && matches!(team.at, crate::domain::world::TeamAt::Attached { .. }))
}

pub fn admit(state: &mut State, ask: AskId, permit: PermitId, owner: LaunchOwner, cwd: Option<Dir>, fx: &mut Fx) {
    let Some(given) = state.permits.get(&permit) else { return refused(fx, ask, Refusal::NotFound) };
    let dir = if matches!(owner, LaunchOwner::Remote { .. }) { None } else { cwd.clone() };
    if given.owner.as_ref() != Some(&owner) || given.dir != dir || !in_place(state, &given.workspace, &owner, cwd.as_ref()) {
        return refused(fx, ask, Refusal::NotFound);
    }
    let workspace = given.workspace.clone();
    // A pane the machine brings up is admitted only as the launch its start
    // hands over. Two permits for one pane, both leased before either was
    // spent: only the first admission goes.
    let refusal = if state.starts.facts.is_some() && owner.pane().is_some() && !super::start::can_admit(state, permit, &owner) {
        Some(Refusal::TargetLeaving)
    } else {
        blocked(&Reading::live(state), &workspace, Some(&owner), dir.as_ref()).or_else(|| pane_busy(state, &owner).then_some(Refusal::Busy))
            .or_else(|| given.place.as_ref().zip(dir.as_ref()).and_then(|(place, dir)| place_refusal(state, &workspace, place, dir)))
    };
    if let Some(refusal) = refusal {
        super::start::turned_away(state, permit);
        return refused(fx, ask, refusal);
    }
    state.permits.remove(&permit);
    let (n, next) = state.next.attempt.next();
    state.next.attempt = next;
    let attempt = AttemptId(n);
    state.attempts.insert(attempt, Attempt { workspace, owner, dir, by: None });
    super::start::admitted(state, permit, attempt);
    fx.answer(ask, Answer::Admitted { attempt });
}

pub fn appeared(state: &mut State, session: SessionId, attempt: Option<AttemptId>, owner: SessionOwner, dir: Option<Dir>) {
    if state.sessions.get(&session).is_some() {
        return;
    }
    // A replay, or a session for another target, cannot release a launch
    // claimed by a close. The host echoes the original admission tag.
    let matched = attempt.filter(|id| state.attempts.get(id).is_some_and(|row| row.owner == owner && row.dir == dir));
    let workspace = matched.and_then(|id| state.attempts.remove(&id)).map(|row| row.workspace).or_else(|| match &owner {
        LaunchOwner::Plugin { workspace, .. } => Some(workspace.clone()),
        LaunchOwner::Pane { pane } | LaunchOwner::Remote { pane } => state.world.panes.get(pane).map(|row| row.workspace.clone()),
    });
    let status = if state.sessions_down || attempt != matched { SessionState::Unconfirmed } else { SessionState::Live };
    state.sessions.insert(session, Session { owner, workspace, dir, attempt: matched, state: status });
}

/// Revoke expired permits and stop sessions whose target was forgotten.
pub fn work(state: &State, mut owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    for &permit in state.permits.keys() {
        owed = owed.after(PERMIT_LIFE, Event::Timer(Timer::Permit { permit }));
    }
    for (&session, row) in state.sessions.open() {
        let forgotten = match &row.owner {
            LaunchOwner::Pane { pane } | LaunchOwner::Remote { pane } => state.forgotten.pane(&state.world, pane),
            LaunchOwner::Plugin { workspace, .. } => state.forgotten.workspaces.contains(workspace),
        };
        if forgotten && !capture::session_in_teardown(state, row) {
            owed = owed.run(Effect::Stop { session });
        }
    }
    owed
}
