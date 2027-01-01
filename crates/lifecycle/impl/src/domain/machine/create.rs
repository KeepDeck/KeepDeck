//! Making things: workspaces, teams with their places, seats, resumed and
//! forked conversations, relocations.
//!
//! A team in a new worktree gets its place from the machine — the first
//! number nobody holds, then the disk's word on it — and a ticket written to
//! the journal before `git worktree add`. A fork is finished only when its
//! pane's launch is bound to the fork's conversation; any other end takes
//! back everything the fork made.

use super::boundary::Boundary;
mod target;
mod team_move;
pub(super) use team_move::{advance_move, moving_team, work_move, TeamMove};
pub(super) use target::{advance_target, begin_target, TargetChange};
pub use target::{check_team_share, TeamShareCheck};
use super::{answer_op, durable, finish, Clean, Effect, Event, Fx, Kind, Op, State, StepResult, Timer, Warning, HOOK_DEADLINE};
use crate::domain::command::{Cmd, Member, Outcome, Revision, TeamPlace, TeamSource};
use crate::domain::dir::Dir;
use crate::domain::doors::{Created, CreateError, LinkedIdentity, LinkedKey, Probe, ProbeFailure, Protection};
use crate::domain::ids::{AttemptId, OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::journal::{Birth, Discard, Step, Ticket, Work};
use crate::domain::model::{Answer, Draft, Folder, Minted, Refusal, RunId, SessionKey, Site};
use crate::domain::places::{self, Held};
use crate::domain::world::{Pane, ProjectFolder, Team, TeamAt, Workspace, World};
use keepdeck_fsm::Owed;
use keepdeck_lifecycle_api::SessionId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CreateStage {
    /// Its place is being chosen and asked of the disk.
    Placing,
    Journaling,
    RollingBack,
    /// The deck is adding the team (or showing a Retry as creating).
    Adding,
    /// `git worktree add` by the ticket.
    Creating,
    /// A receipt from a previous launch awaits a read-only check.
    Verifying,
    /// Its last deck commands are settling.
    Settling,
}

/// A team being made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Create {
    pub team: TeamId,
    pub draft: Draft,
    /// The place it was asked for. None for a creation taken up by its
    /// ticket, which already names the repository, the place and the branch.
    pub site: Option<Site>,
    #[serde(default)]
    pub(super) selection: Option<Box<target::Selection>>,
    pub members: Vec<Member>,
    /// The first member resumes this conversation.
    pub resume: Option<SessionKey>,
    /// That resume's plan did not come within the hook's deadline.
    #[serde(default)]
    pub plan_expired: bool,
    pub retry: bool,
    /// Part of a fork: the fork carries its conversation in once it exists.
    pub for_fork: bool,
    pub ticket: Option<Ticket>,
    /// The next automatic place to ask about.
    pub from: u32,
    /// The place asked of the disk now.
    pub probing: Option<(Dir, String)>,
    pub stage: CreateStage,
    /// A Close took it over: it ends once its git step is back.
    pub abandoned: bool,
    /// The Close that took it over, this launch — the one its checkout is
    /// handed to once git says this ticket made it. None after a restore:
    /// nothing then proves the checkout this ticket's.
    #[serde(default)]
    pub taken_by: Option<OpId>,
    /// `git worktree add` has answered.
    pub created: bool,
    /// Until a queued workspace close can take over, this creation
    /// may still need to settle its own team with Git's answer.
    #[serde(default)]
    deferred: Option<Created>,
    #[serde(default)]
    protected: Option<Protection>,
}

impl Create {
    pub fn new(team: TeamId, draft: Draft, site: Site, members: Vec<Member>, resume: Option<SessionKey>, for_fork: bool) -> Create {
        Create { site: Some(site), members, resume, ..Create::taken_up(team, draft, None, for_fork) }
    }

    /// A creation its ticket describes: a Retry, or one left in the journal.
    /// No source is chosen for it again.
    pub fn of_ticket(team: TeamId, ticket: Option<Ticket>, for_fork: bool) -> Create {
        Create::taken_up(team, Draft(serde_json::Value::Null), ticket, for_fork)
    }

    fn taken_up(team: TeamId, draft: Draft, ticket: Option<Ticket>, for_fork: bool) -> Create {
        Create {
            team,
            draft,
            site: None,
            selection: None,
            members: Vec::new(),
            resume: None,
            plan_expired: false,
            retry: false,
            for_fork,
            ticket,
            from: 1,
            probing: None,
            stage: CreateStage::Placing,
            abandoned: false,
            taken_by: None,
            created: false,
            deferred: None,
            protected: None,
        }
    }

    /// The steps that take back what its ticket made: the checkout, then
    /// the branch it was created on.
    pub(super) fn undo_steps(&self) -> Vec<Step> {
        let Some(ticket) = &self.ticket else { return Vec::new() };
        vec![Step::Checkout { path: ticket.path.clone() }, Step::Branch { repo: ticket.repo.clone(), name: ticket.branch.clone() }]
    }

    pub fn retry(team: TeamId, ticket: Ticket) -> Create {
        let probing = Some((ticket.path.clone(), ticket.branch.clone()));
        Create { retry: true, probing, ..Create::of_ticket(team, Some(ticket), false) }
    }

    /// The folder whose repository its worktree is made from: its ticket's,
    /// or the one its site chose.
    fn source<'a>(&self, ws: &'a Workspace) -> Option<&'a ProjectFolder> {
        match (&self.ticket, &self.site) {
            (Some(ticket), _) => ws.folder_at(&ticket.repo),
            (None, Some(Site::New { source, .. })) => ws.folder(&source.folder_id),
            (None, _) => None,
        }
    }

    /// What its branch starts from. None: the repository's HEAD.
    fn base(&self) -> Option<String> {
        match (&self.ticket, &self.site) {
            (Some(ticket), _) => ticket.base.clone(),
            (None, Some(Site::New { base, .. })) => base.clone(),
            (None, _) => None,
        }
    }

    /// The repository its team's directory was found to be a checkout of.
    fn common(&self) -> Option<Dir> {
        match &self.ticket {
            Some(ticket) => ticket.plan.as_ref().map(|plan| plan.common.clone()),
            None => self.selection.as_ref()?.granted.as_ref()?.git.as_ref().map(|git| git.common.clone()),
        }
    }

    fn protection(&self, state: &State, id: OpId) -> Protection {
        if self.worktree() {
            super::managed::protection(state, id, [self.team.clone()].into(), Default::default())
        } else {
            Protection::default()
        }
    }

    pub(super) fn dispatched(&self) -> bool {
        self.stage == CreateStage::Creating && !self.created
    }

    pub fn uncertain(&self) -> bool {
        self.ticket.as_ref().is_some_and(|ticket| ticket.issue.is_some())
    }

    pub fn worktree(&self) -> bool {
        matches!(self.site, None | Some(Site::New { .. }))
    }

    pub fn journaled(&self) -> Option<Work> {
        let ticket = self.ticket.clone()?;
        (self.worktree() && self.stage != CreateStage::Placing).then(|| Work::Create { team: self.team.clone(), ticket })
    }

    pub fn abandon(&mut self, by: OpId) {
        self.abandoned = true;
        self.taken_by = Some(by);
    }
}

/// A pane added to a team — a seat, or a resume of a recorded conversation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seat {
    #[serde(default)]
    pub assignment_uuid: Option<String>,
    pub team: TeamId,
    pub pane: PaneId,
    pub draft: Draft,
    pub resume: Option<SessionKey>,
    #[serde(default)]
    pub start: Option<Box<super::history::ResumeStart>>,
    /// Its resume's plan did not come within the hook's deadline.
    #[serde(default)]
    pub plan_expired: bool,
}

impl Seat {
    pub fn new(team: TeamId, pane: PaneId, draft: Draft, resume: Option<SessionKey>, assignment_uuid: Option<String>) -> Seat {
        Seat { team, pane, draft, resume, assignment_uuid, start: None, plan_expired: false }
    }
}

/// A member moved to another team that stands, under the role the person
/// picked there if its own cannot come along.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Relocate {
    #[serde(default)]
    pub assignment_uuid: Option<String>,
    pub pane: PaneId,
    pub from: TeamId,
    pub to: TeamId,
    #[serde(default)]
    pub role: Option<String>,
    /// A suspend or a restart of the pane was asked since: the move brings
    /// it up no more.
    #[serde(default)]
    pub outrun: bool,
}

impl Relocate {
    pub fn new(pane: PaneId, from: TeamId, to: TeamId, role: Option<String>, assignment_uuid: Option<String>) -> Relocate {
        Relocate { pane, from, to, role, assignment_uuid, outrun: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ForkStage {
    /// The team made for it is being placed.
    Placing,
    Journaling,
    RollingBack,
    /// The team made for it is being added and created.
    Making,
    /// The plugin's hook is carrying the conversation.
    Forking,
    /// The pane is being added — or the team made for it settled.
    Adding,
    /// Waiting for the pane's launch to be bound to the fork's conversation.
    Binding,
    /// Bound: the scaffolding is removed.
    Finishing,
    /// It did not finish: everything it made is taken back.
    Undoing,
}

/// A conversation carried into a new pane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fork {
    #[serde(default)]
    pub assignment_uuid: Option<String>,
    /// The team it lands on. None only for a fork restored after its pane
    /// went, with no team of its own: one that is only ever taken back.
    pub team: Option<TeamId>,
    pub pane: PaneId,
    pub draft: Draft,
    pub source: SessionKey,
    /// The team made for it, if it makes one.
    pub create: Option<Create>,
    pub stage: ForkStage,
    pub discard: Option<Discard>,
    pub hook_sent: bool,
    pub hook_ended: bool,
    pub expired: bool,
    pub done: Vec<Step>,
    pub failed: bool,
    /// Snapshot once per Git step. A change to unrelated holds must
    /// never dispatch the same removal twice.
    #[serde(default)]
    undo_protected: Option<(Step, Protection)>,
    /// The deck holds its pane — and its team, if it made one.
    pub added: bool,
    /// Taken back: the launches admitted into its checkout before, taken to
    /// the start boundary.
    #[serde(default)]
    pub boundary: Boundary,
}

impl Fork {
    /// Undo runs the plugin discard first, then the checkout and branch.
    pub(super) fn only_git_failed(&self) -> bool {
        self.stage == ForkStage::Undoing && self.failed
            && (self.discard.is_none() || self.done.contains(&Step::Discard))
            && self.create.as_ref().is_some_and(|c| !c.abandoned && c.ticket.as_ref().is_some_and(|t| t.birth.is_some()))
    }

    pub fn new(team: Option<TeamId>, pane: PaneId, draft: Draft, source: SessionKey, create: Option<Create>, assignment_uuid: Option<String>) -> Fork {
        let stage = if create.is_some() { ForkStage::Placing } else { ForkStage::Journaling };
        Fork {
            assignment_uuid,
            team,
            pane,
            draft,
            source,
            create,
            stage,
            discard: None,
            hook_sent: false,
            hook_ended: false,
            expired: false,
            done: Vec::new(),
            failed: false,
            undo_protected: None,
            added: false,
            boundary: Boundary::default(),
        }
    }

    pub fn journaled(&self) -> Work {
        Work::Fork {
            pane: self.pane,
            source: self.source.clone(),
            team: self.create.as_ref().map(|create| create.team.clone()),
            // A checkout a Close took over is the Close's: the entry names it
            // no more, so no later launch takes it back against the consent.
            ticket: self.create.as_ref().filter(|create| !create.abandoned).and_then(|create| create.ticket.clone()),
            discard: self.discard.clone(),
        }
    }

    /// Taken back while its hook is still out: past its deadline, nothing of
    /// it can be waited for. A Close takes it over rather than meets it, and
    /// does not wait for it to end.
    pub fn hook_outstanding(&self) -> bool {
        self.stage == ForkStage::Undoing && self.hook_sent && !self.hook_ended
    }

    /// A Close that has this fork's pane takes the checkout made for it: the
    /// Close's consent decides it — deleted if the person agreed, kept if not
    /// — never the fork's undo. A teardown that is no Close takes nothing.
    fn hand_over(&mut self, taken: Option<Taken>) {
        if let (Some(Taken { by, close: true }), Some(create)) = (taken, self.create.as_mut()) {
            create.abandon(by);
        }
    }
}

/// The ops that change a team's membership and have not settled it yet. A
/// fork changes it from its acceptance: placing and making the team it lands
/// on are part of bringing its pane in, so a Close begun meanwhile waits
/// for it, as for any other landing. One rolling back after its first
/// journal write failed brings nothing in.
pub fn membership_pending(op: &Op, saved: Option<Revision>) -> bool {
    let unsettled = |pred: fn(&Cmd) -> bool| op.sent.iter().any(|sent| pred(&sent.cmd) && !sent.settled(saved));
    match &op.kind {
        Kind::Seat(_) => op.ask.is_some() || unsettled(|cmd| matches!(cmd, Cmd::AddPane { .. })),
        Kind::Relocate(_) => op.ask.is_some() || unsettled(|cmd| matches!(cmd, Cmd::MovePane { .. })),
        Kind::Fork(fork) => match fork.stage {
            ForkStage::Placing | ForkStage::Journaling | ForkStage::Making | ForkStage::Forking => !fork.expired,
            ForkStage::RollingBack => false,
            ForkStage::Adding => true,
            ForkStage::Binding | ForkStage::Finishing | ForkStage::Undoing => unsettled(|cmd| matches!(cmd, Cmd::AddPane { .. })),
        },
        _ => false,
    }
}

/// The pane an additive operation is still bringing in, and the team it
/// lands on — while its membership is not settled. A Close begun now waits
/// for it and takes it, so the Close's dialog shows it.
pub fn landing(op: &Op, saved: Option<Revision>) -> Option<(TeamId, PaneId)> {
    if !membership_pending(op, saved) {
        return None;
    }
    match &op.kind {
        Kind::Seat(seat) => Some((seat.team.clone(), seat.pane)),
        Kind::Fork(fork) => fork.team.clone().map(|team| (team, fork.pane)),
        Kind::Relocate(relocate) => Some((relocate.to.clone(), relocate.pane)),
        _ => None,
    }
}

/// The team `op` brings `pane` in on, and the creation that makes that
/// team when `op` makes it too.
pub fn brings_in(op: &Op, pane: PaneId) -> Option<(&TeamId, Option<&Create>)> {
    match &op.kind {
        Kind::Seat(seat) if seat.pane == pane => Some((&seat.team, None)),
        Kind::Fork(fork) if fork.pane == pane => fork.team.as_ref().map(|team| (team, fork.create.as_ref())),
        Kind::Create(create) if create.members.iter().any(|member| member.pane == pane) => Some((&create.team, Some(&**create))),
        _ => None,
    }
}

pub fn touched_teams(op: &Op) -> Vec<TeamId> {
    match &op.kind {
        Kind::Seat(seat) => vec![seat.team.clone()],
        Kind::Fork(fork) => fork.team.iter().cloned().collect(),
        Kind::Relocate(relocate) => vec![relocate.from.clone(), relocate.to.clone()],
        _ => Vec::new(),
    }
}

/// Whether a fork not bound yet makes `team`: until it is bound, a fork
/// that does not finish takes back the team made for it whole.
pub fn unbound_fork_makes(state: &State, team: &TeamId) -> bool {
    state.ops.values().any(|op| match &op.kind {
        Kind::Fork(fork) => fork.stage != ForkStage::Finishing && fork.create.as_ref().is_some_and(|create| &create.team == team),
        _ => false,
    })
}

/// The conversation an operation holds for a resume, while it goes.
pub fn reserves(op: &Op) -> Option<&SessionKey> {
    match &op.kind {
        Kind::Seat(seat) => seat.resume.as_ref(),
        Kind::Create(create) => create.resume.as_ref(),
        _ => None,
    }
}

/// A worker's protection snapshot cannot gain a new occupant. Hold both
/// spellings from dispatch until the answer, including restored removals.
pub(super) fn dispatched(state: &State) -> impl Iterator<Item = &Dir> {
    let creating = state.ops.values().filter_map(create_of).filter(|c| c.dispatched()).filter_map(|c| c.ticket.as_ref());
    let undoing = state.ops.values().filter_map(|op| {
        let Kind::Fork(fork) = &op.kind else { return None };
        let (Step::Checkout { .. }, _) = fork.undo_protected.as_ref()? else { return None };
        fork.create.as_ref()?.ticket.as_ref()
    });
    let closing = state.ops.values().filter_map(Op::teardown).flat_map(super::Teardown::removing);
    let removing = state.ops.values().filter_map(|op| match &op.kind {
        Kind::RemoveUnheld(job) if job.running.is_some() => Some(&job.path),
        _ => None,
    });
    creating.chain(undoing).chain(closing)
        .flat_map(|t| std::iter::once(&t.path).chain(t.plan.iter().map(|plan| &plan.destination)))
        .chain(removing)
}

pub(super) fn reserved(state: &State, path: &Dir) -> bool {
    dispatched(state).any(|dir| dir.overlaps(path))
}

/// The worktree an operation makes, for its own team or for a standing one.
pub(super) fn create_of(op: &Op) -> Option<&Create> {
    match &op.kind {
        Kind::MoveTeam(change) => change.making(),
        _ => team_made_by(op),
    }
}

/// The team an operation brings into being. It has nowhere else to run.
pub(super) fn team_made_by(op: &Op) -> Option<&Create> {
    match &op.kind {
        Kind::Create(create) => Some(&**create),
        Kind::Fork(fork) => fork.create.as_ref(),
        _ => None,
    }
}

/// An operation's ticket or the place it is asking about is a folder that `meets`.
/// A creation holds its place — its ticket's folder, or the one it probes —
/// until a Close takes it over: then the place is the close's, deleted by
/// its consent or kept.
pub fn holds_folder(op: &Op, meets: impl Fn(&Dir) -> bool) -> bool {
    create_of(op).is_some_and(|create| {
        !create.abandoned
            && (create.ticket.as_ref().is_some_and(|ticket| meets(&ticket.path)) || create.probing.as_ref().is_some_and(|(path, _)| meets(path)))
    })
}

/// A creation of one of these teams is still in `git worktree add`.
pub fn still_creating_for(op: &Op, teams: &[TeamId]) -> bool {
    create_of(op).is_some_and(|create| teams.contains(&create.team) && create.stage == CreateStage::Creating && !create.created)
}

/// The project folder a live writer answers for: the one its team's receipt
/// names, the one that stands at `dir`, or the one the team's saved source
/// names. None when nothing proves one: an equal repository only says what
/// conflicts, and no other folder is taken once the evidence is lost.
///
/// `registration` is the linked checkout found at `dir` now. A worktree made
/// again at the same path is not the one the team was given, so it is refused.
pub(super) fn write_source<'a>(
    state: &'a State, workspace: &WorkspaceId, team: Option<&TeamId>, dir: &Dir, registration: Option<&LinkedKey>,
) -> Result<Option<&'a ProjectFolder>, Refusal> {
    let Some(ws) = state.world.workspaces.get(workspace) else { return Ok(None) };
    let Some(id) = team else { return Ok(ws.folder_at(dir)) };
    let Some(row) = state.world.teams.get(id) else { return Ok(None) };
    let receipt = match &row.at {
        TeamAt::Attached { cwd, branch } => super::queries::owner(state, std::slice::from_ref(id), cwd, branch.as_deref()),
        _ => None,
    };
    let born = receipt.and_then(|receipt| receipt.ticket.birth.as_deref()).map(birth_key);
    let saved = state.starts.facts.as_ref()
        .and_then(|facts| facts.workspaces.get(workspace)?.teams.get(id))
        .filter(|at| Dir::new(&at.cwd) == *dir)
        .and_then(|at| at.source.as_ref());
    let bound = saved.and_then(|source| source.registration.as_ref());
    if bound.or(born.as_ref()).is_some_and(|known| Some(known) != registration) {
        return Err(Refusal::TargetLeaving);
    }
    // The person may have chosen a later checkout at the path of a made one.
    let receipt = receipt.filter(|_| born.as_ref() == registration);
    if let Some(folder) = ws.folder_at(receipt.map_or(dir, |receipt| &receipt.ticket.repo)) {
        return Ok(Some(folder));
    }
    Ok(saved.filter(|source| source.registration.is_some())
        .and_then(|source| ws.folder(&source.folder_id))
        .filter(|folder| row.common.is_some() && folder.common == row.common))
}

fn shares_space(asking: &ProjectFolder, other: Option<&ProjectFolder>, strict: bool) -> bool {
    if strict {
        spaces_overlap(asking.common.as_ref(), other.and_then(|folder| folder.common.as_ref()))
    } else {
        other.is_none_or(|folder| asking.branch_space() == folder.branch_space())
    }
}

/// A receipt identifies the repository even when the checkout is elsewhere.
/// Without one, the repository found at the team's directory does, and only
/// then the folder it was attached by.
pub(super) fn shares_branches(state: &State, asking: &ProjectFolder, id: &TeamId, team: &Team, strict: bool) -> bool {
    let (path, plan) = match &team.at {
        TeamAt::Attached { cwd, branch } => {
            let receipt = super::queries::owner(state, std::slice::from_ref(id), cwd, branch.as_deref());
            (Some(cwd), receipt.and_then(|r| r.ticket.plan.as_ref()))
        }
        TeamAt::Creating { ticket, .. } | TeamAt::Failed { ticket } => (Some(&ticket.repo), ticket.plan.as_ref()),
        TeamAt::Unplaced { path, .. } => (path.as_ref(), None),
    };
    if let Some(common) = plan.map(|plan| &plan.common).or(team.common.as_ref()) {
        return spaces_overlap(asking.common.as_ref(), Some(common));
    }
    let ws = state.world.workspaces.get(&team.workspace);
    let source = ws.and_then(|ws| ws.folder_at(path?));
    match (source, ws, &team.at) {
        // Nothing was found out about its directory. What it holds is in the
        // repository of some folder of its project.
        (None, Some(ws), TeamAt::Attached { .. } | TeamAt::Unplaced { .. }) if !ws.folders.is_empty() => {
            ws.folders.iter().any(|folder| shares_space(asking, Some(folder), strict))
        }
        _ => shares_space(asking, source, strict),
    }
}

/// Every folder and branch held against a place of `source`. A path is one
/// place on disk, so every workspace's count. A branch name is unique within
/// a repository: the branches of every workspace on the same one — its
/// folder opened twice, or two of its worktrees — count, and an unrelated
/// repository's do not. A close's are counted by the repository it keeps
/// with them, its workspace's row gone or not.
///
/// Exempt only the verified attachment. Another owner of the same name,
/// including a cleanup or concurrent writer, keeps its own reservation.
pub(super) fn held_except(state: &State, source: Option<&ProjectFolder>, attachment: Option<&TeamId>) -> Held {
    let same_repository = |origin: Option<&Dir>| spaces_overlap(source.and_then(|folder| folder.common.as_ref()), origin);
    let mut held = Held::default();
    let mut hold = |path: &Dir, branches: &mut dyn Iterator<Item = String>, shared: bool| {
        held.paths.insert(path.clone());
        if shared {
            held.branches.extend(branches);
        }
    };
    for (id, team) in &state.world.teams {
        let shared = source.is_some_and(|folder| shares_branches(state, folder, id, team, attachment.is_some()));
        match &team.at {
            TeamAt::Attached { cwd, branch } => {
                hold(cwd, &mut branch.clone().into_iter(), shared && Some(id) != attachment);
            }
            TeamAt::Creating { ticket, .. } | TeamAt::Failed { ticket } => {
                hold(&ticket.path, &mut std::iter::once(ticket.branch.clone()), shared);
            }
            TeamAt::Unplaced { path, branch } => {
                if let Some(path) = path {
                    hold(path, &mut branch.clone().into_iter(), shared);
                }
            }
        }
    }
    for op in state.ops.values() {
        if let Some(job) = super::managed::job(op) {
            let ticket = &job.request.ticket;
            let shared = source.is_some_and(|folder| folder.branch_space() == &job.space);
            hold(&Dir::new(&ticket.path), &mut ticket.branch.clone().into_iter(), shared);
            if let Some(path) = job.destination() {
                hold(&path, &mut std::iter::empty(), shared);
            }
        }
        if let Some(create) = create_of(op) {
            let shared = match create.ticket.as_ref().and_then(|ticket| ticket.plan.as_ref()) {
                Some(plan) => same_repository(Some(&plan.common)),
                None => state.world.workspaces.get(&op.workspace).is_none_or(|ws| {
                    source.is_some_and(|folder| shares_space(folder, create.source(ws), attachment.is_some()))
                }),
            };
            if let Some(ticket) = &create.ticket {
                hold(&ticket.path, &mut std::iter::once(ticket.branch.clone()), shared);
            }
            if let Some((path, branch)) = &create.probing {
                hold(path, &mut std::iter::once(branch.clone()), shared);
            }
        }
        if let Some(teardown) = op.teardown() {
            // Until the last answer arrives the worker may already have
            // released the repository lock with another name in flight.
            let shared = same_repository(teardown.space.as_ref());
            for removal in &teardown.removals {
                let repo = removal.owner.as_ref().and_then(|r| r.ticket.plan.as_ref()).map(|p| &p.common);
                hold(&removal.path, &mut removal.branches.iter().cloned(), repo.map_or(shared, |dir| same_repository(Some(dir))));
            }
            for folder in &teardown.consent.folders {
                let shared = same_repository(teardown.repository(state, folder));
                held.reading |= teardown.reading.contains(&folder.path) && shared;
                hold(&folder.path, &mut folder.branch.clone().into_iter(), shared);
            }
        }
    }
    for writer in state.writers.values() {
        if same_repository(writer.space.as_ref()) {
            held.branches.extend(writer.branches.iter().cloned());
        }
    }
    held.paths.extend(super::managed::protected(state, None));
    held
}

/// A Git writer or cleanup can outlive both its workspace row and the binding to
/// the original checkout. Only two known, distinct repositories exclude it.
pub(super) fn spaces_overlap(a: Option<&Dir>, b: Option<&Dir>) -> bool {
    a.zip(b).is_none_or(|(a, b)| a == b)
}

fn create_mut(op: &mut Op) -> Option<&mut Create> {
    match &mut op.kind {
        Kind::Create(create) => Some(&mut **create),
        Kind::MoveTeam(change) => Some(&mut change.create),
        Kind::Fork(fork) => fork.create.as_mut(),
        _ => None,
    }
}

/// Choose the place to ask the disk about, or refuse when there is none.
/// Returns the refusal that ends the operation, if one does.
fn place(state: &mut State, id: OpId) -> Option<Refusal> {
    let op = &state.ops[&id];
    let workspace = op.workspace.clone();
    let create = create_of(op).expect("a creation");
    if create.probing.is_some() || create.ticket.is_some() {
        return None;
    }
    let Some(Site::New { place: chosen, .. }) = &create.site else { return None };
    let ws = state.world.workspaces.get(&workspace)?;
    let Some(source) = create.source(ws) else { return Some(Refusal::WorkspaceChanged) };
    let held = held_except(state, Some(source), None);
    let candidate = match chosen {
        Some(manual) => {
            // A place typed by hand meets the same rule — held by anyone,
            // and it is refused, never moved aside.
            if held.holds(&manual.path, &manual.branch) {
                return Some(Refusal::LocationHeld);
            }
            (manual.path.clone(), manual.branch.clone())
        }
        None => {
            let name = ws.tree_name(source);
            let Some(base) = &ws.tree_base(source) else { return Some(Refusal::LocationHeld) };
            let Some(n) = places::first_free(&held, base, name, create.from) else { return Some(Refusal::LocationHeld) };
            (places::path(base, name, n), places::branch(name, n))
        }
    };
    if super::managed::reserved(state, &candidate.0)
        || state.world.workspaces.values().filter_map(|row| row.base.as_ref()).any(|base| candidate.0.contains(base))
    {
        return Some(Refusal::LocationHeld);
    }
    let op = state.ops.get_mut(&id).expect("the op");
    create_mut(op).expect("a creation").probing = Some(candidate);
    None
}

pub fn probed(state: &mut State, id: OpId, path: Dir, result: Probe, fx: &mut Fx) {
    let Some(workspace) = state.ops.get(&id).map(|op| op.workspace.clone()) else { return };
    let ws = state.world.workspaces.get(&workspace).cloned();
    let held = result.as_ref().is_ok_and(|plan| reserved(state, &plan.destination));
    let Some(op) = state.ops.get_mut(&id) else { return };
    let Some(create) = create_mut(op) else { return };
    if create.probing.as_ref().map(|(probed, _)| probed) != Some(&path) {
        return;
    }
    let (path, branch) = create.probing.take().expect("probing");
    let manual = create.retry || matches!(create.site, Some(Site::New { place: Some(_), .. }));
    let Ok(plan) = result else {
        if manual || result == Err(ProbeFailure::Unavailable) || create.from >= 100 {
            answer_op(op, fx, Answer::refused(Refusal::LocationHeld));
            state.ops.remove(&id);
        } else {
            let number = path.as_str().rsplit('-').next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(create.from);
            create.from = number.saturating_add(1);
        }
        return;
    };
    let Some(ws) = ws else { return };
    let source = create.source(&ws);
    // The folder now holds another repository than the one shown.
    let moved = create.ticket.is_none() && source.is_none_or(|folder| {
        matches!(&create.site, Some(Site::New { source: shown, .. }) if shown.checkout != plan.checkout_key(&folder.path))
    });
    let (Some(folder), false) = (source, moved) else {
        let refusal = if create.retry { Refusal::LocationHeld } else { Refusal::WorkspaceChanged };
        answer_op(op, fx, Answer::refused(refusal));
        state.ops.remove(&id);
        return;
    };
    let base = create.base();
    let mut ticket = create.ticket.take().unwrap_or_else(|| Ticket {
        plan: None, birth: None, issue: None, repo: folder.path.clone(), path, branch, base,
    });
    if held || folder.common.as_ref().is_some_and(|common| common != &plan.common)
        || ticket.plan.as_ref().is_some_and(|old| old.common_id != plan.common_id || old.root_id != plan.root_id || old.destination != plan.destination)
    {
        answer_op(op, fx, Answer::refused(Refusal::LocationHeld));
        state.ops.remove(&id);
        return;
    }
    ticket.plan = Some(plan);
    create.ticket = Some(ticket);
    create.stage = CreateStage::Journaling;
    if let Kind::Fork(fork) = &mut op.kind {
        fork.stage = ForkStage::Journaling;
    }
}

/// A taken-over creation's checkout, proved this ticket's, goes to the close
/// that took it — as one of the folders it may delete, when the person
/// agreed to the creation's ticket. Its entry carries it from here.
fn hand_over(state: &mut State, close: OpId, creation: OpId, ticket: Ticket) {
    let Some(teardown) = state.ops.get_mut(&close).and_then(Op::teardown_mut) else { return };
    let consent = &mut teardown.consent;
    if consent.tickets.contains(&creation) && !consent.folders.iter().any(|folder| folder.path == ticket.path) {
        consent.folders.push(Folder { repo: ticket.repo, path: ticket.path, branch: Some(ticket.branch), stays: false });
    }
}

/// Whether a taken-over creation may let its entry go: the checkout it
/// handed to its close is on that close's entry on disk — or it handed
/// nothing. Until then its own entry is the trace of a checkout the close
/// is to delete, and a crash must not lose both.
fn handed_over(state: &State, create: &Create) -> bool {
    let (Some(close), Some(ticket)) = (create.taken_by, &create.ticket) else { return true };
    let Some(op) = state.ops.get(&close) else { return true };
    let Some(teardown) = op.teardown() else { return true };
    // A queued close can still be refused even if it would keep the checkout.
    if teardown.phase == super::TearPhase::Queued {
        return false;
    }
    if !teardown.consent.folders.iter().any(|folder| folder.path == ticket.path) {
        return true;
    }
    let written = op.book.as_ref().and_then(|book| book.written.as_ref());
    written.is_some_and(|entry| matches!(&entry.work, Work::Close { consent, .. } if consent.folders.iter().any(|folder| folder.path == ticket.path)))
}

/// A refused close leaves every add it was waiting on with its owner.
pub(super) fn release_creations(state: &mut State, close: OpId, fx: &mut Fx) {
    let mut answers = Vec::new();
    for (&id, op) in &mut state.ops {
        let Kind::Create(create) = &mut op.kind else { continue };
        if create.stage == CreateStage::Creating && create.taken_by == Some(close) {
            create.taken_by = None;
            create.abandoned = false;
            if let Some(result) = create.deferred.take() {
                answers.push((id, result));
            }
        }
    }
    for (id, result) in answers {
        apply_created(state, id, result, fx);
    }
}

pub fn verified(state: &mut State, id: OpId, result: Result<(), String>, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    if op.owed { return }
    let Some(create) = create_mut(op).filter(|create| create.stage == CreateStage::Verifying) else { return };
    let ticket = create.ticket.as_ref().expect("recovering a receipt");
    if let Err(reason) = result {
        fx.warn(Warning::CreationUncertain { op: id, path: ticket.path.clone(), reason });
        match &mut op.kind {
            Kind::MoveTeam(change) => team_move::unproven(change),
            _ => op.owed = true,
        }
        return;
    }
    let birth = ticket.birth.clone().expect("recovering a receipt");
    create.stage = CreateStage::Creating;
    create.created = true;
    apply_created(state, id, Ok(birth), fx);
}

pub fn created(state: &mut State, id: OpId, result: Created, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    let workspace = op.workspace.clone();
    let Some(create) = create_mut(op) else { return };
    if create.stage != CreateStage::Creating || create.created {
        return;
    }
    create.created = true;
    if let Ok(birth) = &result {
        let ticket = create.ticket.as_mut().expect("a ticket");
        ticket.birth = Some(birth.clone());
        state.receipts.push(crate::domain::journal::Receipt {
            op: id, workspace, team: create.team.clone(), ticket: ticket.clone(),
        });
    }
    apply_created(state, id, result, fx);
}

fn apply_created(state: &mut State, id: OpId, result: Created, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    if matches!(op.kind, Kind::MoveTeam(_)) {
        return team_move::made(state, id, result, fx);
    }
    let workspace = op.workspace.clone();
    let Some(create) = create_mut(op) else { return };
    let ticket = create.ticket.clone().expect("a ticket");
    let team = create.team.clone();
    let for_fork = create.for_fork;
    match result {
        Err(CreateError::Uncertain { issue, reason }) => {
            fx.warn(Warning::CreationUncertain { op: id, path: ticket.path, reason });
            create.ticket.as_mut().expect("a ticket").issue = Some(issue);
        }
        outcome if create.abandoned => {
            // Only a successful add can hand its checkout to the Close.
            create.deferred = Some(outcome);
            if let (Some(Ok(_)), Some(by)) = (&create.deferred, create.taken_by) {
                hand_over(state, by, id, ticket);
            }
        }
        Ok(_) => {
            if let Some(row) = state.world.teams.get_mut(&team) {
                row.at = TeamAt::Attached { cwd: ticket.path.clone(), branch: Some(ticket.branch.clone()) };
                for (id, pane) in &mut state.world.panes {
                    if pane.team == team && pane.start.is_none() && !state.usage.panes.contains(id) {
                        pane.start = Some(ticket.path.clone());
                    }
                }
            }
            if !for_fork {
                let source = state.world.workspaces.get(&workspace).and_then(|ws| made_source(ws, &ticket));
                op.send(Cmd::SettleTeam { workspace, team, cwd: ticket.path, branch: Some(ticket.branch), source });
                if let Some(create) = create_mut(op) {
                    create.stage = CreateStage::Settling;
                }
            }
        }
        Err(CreateError::Refused(reason)) => {
            fx.warn(Warning::WorktreeNotCreated { op: id, path: ticket.path.clone(), reason: reason.clone() });
            if let Some(row) = state.world.teams.get_mut(&team) {
                row.at = TeamAt::Failed { ticket };
            }
            op.send(Cmd::FailTeam { workspace, team, reason });
            if let Some(create) = create_mut(op) {
                create.stage = CreateStage::Settling;
                // A failed fork owns only its new rows. Drop the claim
                // before the rollback takes launches or stops sessions.
                if create.for_fork {
                    create.ticket = None;
                }
            }
            if let Kind::Fork(fork) = &mut op.kind {
                fork.stage = ForkStage::Undoing;
            }
        }
    }
}

/// The outcome of the first command of this kind, if it came.
fn outcome_of(op: &Op, pred: impl Fn(&Cmd) -> bool) -> Option<Option<&Outcome>> {
    op.sent.iter().find(|sent| pred(&sent.cmd)).map(|sent| sent.outcome.as_ref())
}

/// The owner's refusal an outcome carries, if it is one.
fn refused(outcome: &Outcome) -> Option<Refusal> {
    match outcome {
        Outcome::Rejected { why } => Some(Refusal::Rejected { why: why.clone() }),
        _ => None,
    }
}

pub fn advance_create(state: &mut State, id: OpId, fx: &mut Fx) {
    let stage = match &state.ops[&id].kind {
        Kind::Create(create) => create.stage,
        _ => return,
    };
    let saved = state.saved;
    match stage {
        CreateStage::Placing => {
            // A Close took it over before it made anything: no ticket, and
            // nowhere left to add the team. The disk's answer to a place still
            // being asked about finds nobody.
            if create_of(&state.ops[&id]).is_some_and(|create| create.abandoned) {
                let op = state.ops.get_mut(&id).expect("the op");
                answer_op(op, fx, Answer::refused(Refusal::TargetLeaving));
                state.ops.remove(&id);
                return;
            }
            if let Some(refusal) = place(state, id) {
                let op = state.ops.get_mut(&id).expect("the op");
                answer_op(op, fx, Answer::refused(refusal));
                state.ops.remove(&id);
                return;
            }
            let op = state.ops.get_mut(&id).expect("the op");
            let Kind::Create(create) = &mut op.kind else { return };
            if !create.worktree() {
                create.stage = CreateStage::Adding;
            }
        }
        CreateStage::Journaling => {
            if durable(id, &state.ops[&id], state.saved) {
                let op = state.ops.get_mut(&id).expect("the op");
                let Kind::Create(create) = &mut op.kind else { return };
                create.stage = CreateStage::Adding;
            }
        }
        CreateStage::RollingBack => {}
        CreateStage::Verifying => {
            let Some(create) = create_of(&state.ops[&id]).filter(|c| c.protected.is_none()) else { return };
            let protected = create.protection(state, id);
            if let Some(create) = state.ops.get_mut(&id).and_then(create_mut) {
                create.protected = Some(protected);
            }
        }
        CreateStage::Adding => add_team(state, id, fx),
        CreateStage::Creating => {
            let op = &state.ops[&id];
            if let Kind::Create(create) = &op.kind {
                if create.abandoned && create.created && handed_over(state, create) {
                    finish(state, id);
                }
            }
        }
        CreateStage::Settling => {
            if state.ops[&id].all_settled(saved) {
                finish(state, id);
            }
        }
    }
}

/// The deck knows where a member runs when it seats it. An archive can
/// already ask about the pane before its first start facts arrive.
fn seat_pane(world: &mut World, workspace: WorkspaceId, team: TeamId, pane: PaneId, outcome: &Outcome, resume: Option<&super::history::ResumeStart>) {
    let remote = matches!(outcome, Outcome::Seated { panes, remote, .. } if panes.contains(&pane) && remote.contains(&pane));
    let start = resume.map(|start| Dir::new(&start.cwd)).or_else(|| world.team_cwd(&team));
    world.panes.insert(pane, Pane { start, workspace, team, remote, suspended: false });
}

/// The deck adds the team with its members — or shows a Retry as creating —
/// after the resume plan, if the first member resumes.
fn add_team(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = state.ops.get_mut(&id).expect("the op");
    let workspace = op.workspace.clone();
    let Kind::Create(create) = &op.kind else { return };
    let create = create.clone();
    if create.abandoned {
        answer_op(op, fx, Answer::refused(Refusal::TargetLeaving));
        finish(state, id);
        return;
    }
    if let (Some(source), Some(first)) = (&create.resume, create.members.first()) {
        if create.plan_expired {
            return plan_expired(state, id, fx);
        }
        match outcome_of(op, |cmd| matches!(cmd, Cmd::PrepareResume { .. })) {
            None => {
                op.send(Cmd::PrepareResume { start: None, workspace, pane: first.pane, source: source.clone(), draft: first.draft.clone() });
                return;
            }
            Some(None) => return,
            Some(Some(outcome)) => {
                if let Some(refusal) = refused(outcome) {
                    answer_op(op, fx, Answer::refused(refusal));
                    finish(state, id);
                    return;
                }
            }
        }
    }
    let is_add = |cmd: &Cmd| matches!(cmd, Cmd::AddTeam { .. } | Cmd::RetryTeam { .. });
    match outcome_of(&state.ops[&id], is_add) {
        None => {
            let cmd = if create.retry {
                Cmd::RetryTeam { workspace, team: create.team.clone() }
            } else {
                let Some(place) = team_place(state, &workspace, &create, id) else { return workspace_gone(state, id, fx) };
                Cmd::AddTeam { workspace: workspace.clone(), team: create.team.clone(), draft: create.draft.clone(), place, members: create.members.clone() }
            };
            let op = state.ops.get_mut(&id).expect("the op");
            op.send(cmd);
        }
        Some(None) => {}
        Some(Some(outcome)) => {
            if let Some(refusal) = refused(outcome) {
                let op = state.ops.get_mut(&id).expect("the op");
                answer_op(op, fx, Answer::refused(refusal));
                finish(state, id);
                return;
            }
            if create.selection.is_some() && !state.ops[&id].all_settled(state.saved) {
                return;
            }
            let Some(at) = made_team_at(state, &workspace, &create, id) else { return workspace_gone(state, id, fx) };
            let minted = Minted {
                team: Some(create.team.clone()),
                panes: create.members.iter().map(|member| member.pane).collect(),
                ..Minted::default()
            };
            let protected = create.protection(state, id);
            if let Some(folder) = create.selection.as_ref().and_then(|s| s.granted.as_ref()?.attach.as_deref()) {
                let project = state.world.workspaces.get_mut(&workspace).expect("held project");
                // A reloaded deck may already contain the whole write.
                if project.folder(&folder.id).is_none() {
                    project.folders.push(super::project::observed(folder.clone()));
                }
            }
            state.world.teams.insert(create.team.clone(), Team { workspace: workspace.clone(), at, common: create.common() });
            for member in &create.members {
                seat_pane(&mut state.world, workspace.clone(), create.team.clone(), member.pane, outcome, None);
            }
            let saved_seat = create.selection.is_some().then(|| (minted.panes.clone(), outcome.revision()));
            let op = state.ops.get_mut(&id).expect("the op");
            answer_op(op, fx, Answer::Accepted { op: id, minted });
            let Kind::Create(create) = &mut op.kind else { return };
            create.protected = Some(protected);
            create.stage = if create.worktree() { CreateStage::Creating } else { CreateStage::Settling };
            if let Some((panes, revision)) = saved_seat {
                super::start::seated(state, id, panes, revision);
            }
        }
    }
}

/// Where a made team goes on the deck: its ticket's checkout, or the folder
/// it attaches to. None once its workspace is gone.
fn team_place(state: &State, workspace: &WorkspaceId, create: &Create, id: OpId) -> Option<TeamPlace> {
    Some(match &create.ticket {
        Some(ticket) => TeamPlace::Provisioning { op: id, repo: Some(ticket.repo.clone()), path: ticket.path.clone(), branch: ticket.branch.clone(), base: ticket.base.clone() },
        None if create.selection.is_some() => create.selection.as_ref()?.place(create.site.as_ref()?),
        None => {
            let (cwd, source) = attached_folder(state, workspace, create.site.as_ref()?)?;
            TeamPlace::Attached { cwd, branch: None, source: Some(source) }
        }
    })
}

/// Where a made team runs once the deck holds it: its ticket's checkout,
/// being created, or the folder it attaches to. None once its workspace is
/// gone.
fn made_team_at(state: &State, workspace: &WorkspaceId, create: &Create, id: OpId) -> Option<TeamAt> {
    Some(match &create.ticket {
        Some(ticket) => TeamAt::Creating { op: id, ticket: ticket.clone() },
        None if create.selection.is_some() => {
            state.world.workspaces.get(workspace)?;
            let destination = create.selection.as_ref()?.granted.as_ref()?.destination();
            TeamAt::Attached { cwd: destination.cwd, branch: destination.branch }
        }
        None => TeamAt::Attached { cwd: attached_folder(state, workspace, create.site.as_ref()?)?.0, branch: None },
    })
}

/// The folder a made worktree belongs to, by its receipt. None when nothing
/// proves it: the team then keeps its directory alone.
pub(super) fn made_source(ws: &Workspace, ticket: &Ticket) -> Option<TeamSource> {
    let (plan, birth) = (ticket.plan.as_ref()?, ticket.birth.as_ref()?);
    let folder = ws.folder_at(&ticket.repo)?;
    if folder.common.as_ref().is_some_and(|common| common != &plan.common) {
        return None;
    }
    Some(TeamSource {
        folder_id: folder.id.clone(),
        registration: Some(birth_key(birth)),
    })
}

fn birth_key(birth: &Birth) -> LinkedKey {
    LinkedIdentity { checkout: birth.checkout.clone(), admin: birth.admin.clone() }.key()
}

/// The project folder a team that makes no worktree runs in, when no disk
/// check stands behind its choice. None once the project no longer has it.
fn attached_folder(state: &State, workspace: &WorkspaceId, site: &Site) -> Option<(Dir, TeamSource)> {
    let Site::Existing { cwd } = site else { return None };
    let folder = state.world.workspaces.get(workspace)?.folder_at(cwd)?;
    Some((cwd.clone(), TeamSource { folder_id: folder.id.clone(), registration: None }))
}

/// The workspace an operation adds to is gone: an owner answered after its
/// close, or out of order. Nothing more is added to it. The operation is
/// refused and owed: it neither runs on nor ends, and what it journaled is
/// taken up by the next launch.
fn workspace_gone(state: &mut State, id: OpId, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    fx.warn(Warning::WorkspaceGone { op: id });
    answer_op(op, fx, Answer::refused(Refusal::NotFound));
    op.owed = true;
}

pub fn work(state: &State, id: OpId, op: &Op, create: &Create, owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    owe_plan_deadline(id, op, create.plan_expired, work_create(state, id, op, create, owed))
}

/// Whether the operation's resume plan was asked of the page and has not
/// come back.
fn plan_outstanding(op: &Op) -> bool {
    op.sent.iter().any(|sent| matches!(sent.cmd, Cmd::PrepareResume { .. }) && !sent.answered())
}

/// A resume's plan is a plugin's hook the machine waits on, like the fork
/// step: it has the same deadline, so a hook that hangs holds nothing —
/// least of all a Close of its workspace — for longer.
pub fn owe_plan_deadline(id: OpId, op: &Op, expired: bool, owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    if expired || !plan_outstanding(op) {
        return owed;
    }
    owed.after(HOOK_DEADLINE, Event::Timer(Timer::Plan { op: id }))
}

/// The deadline of a resume's plan is up: the operation is refused, and the
/// page drops whatever plan its hook delivers late.
pub fn plan_deadline(state: &mut State, id: OpId) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    if !plan_outstanding(op) {
        return;
    }
    let expired = match &mut op.kind {
        Kind::Seat(seat) => &mut seat.plan_expired,
        Kind::Create(create) => &mut create.plan_expired,
        _ => return,
    };
    if *expired {
        return;
    }
    *expired = true;
    op.send(Cmd::DropBuild { op: id });
}

/// A resume whose plan did not come: the person hears the refusal at once,
/// and nothing of it goes on — not a plan that comes after. The operation
/// ends once the page has dropped that plan.
fn plan_expired(state: &mut State, id: OpId, fx: &mut Fx) {
    let saved = state.saved;
    let op = state.ops.get_mut(&id).expect("the op");
    answer_op(op, fx, Answer::refused(Refusal::PlanExpired));
    let dropped = op.sent.iter().filter(|sent| matches!(sent.cmd, Cmd::DropBuild { .. })).all(|sent| sent.settled(saved));
    if dropped {
        finish(state, id);
    }
}

fn work_create(state: &State, id: OpId, op: &Op, create: &Create, mut owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    if let Some((path, branch)) = &create.probing {
        let repo = match &create.ticket {
            Some(ticket) => Some(ticket.repo.clone()),
            None => state.world.workspaces.get(&op.workspace).and_then(|ws| create.source(ws)).map(|folder| folder.path.clone()),
        };
        if let Some(repo) = repo {
            owed = owed.run(Effect::Probe { op: id, repo, path: path.clone(), branch: branch.clone(), base: create.base() });
        }
    }
    if create.stage == CreateStage::Verifying {
        let ticket = Box::new(create.ticket.clone().expect("recovering a receipt"));
        return owed.run(Effect::VerifyCreated { op: id, ticket, protected: create.protected.clone().expect("verification holds") });
    }
    if create.dispatched() {
        if let Some(ticket) = &create.ticket {
            owed = owed.run(Effect::CreateWorktree { op: id, workspace: op.workspace.clone(), team: create.team.clone(), ticket: ticket.clone(), protected: create.protected.clone().expect("creation holds") });
        }
    }
    owed
}

pub fn advance_seat(state: &mut State, id: OpId, fx: &mut Fx) {
    let saved = state.saved;
    let op = state.ops.get_mut(&id).expect("the op");
    let workspace = op.workspace.clone();
    let Kind::Seat(seat) = &op.kind else { return };
    let seat = seat.clone();
    if let Some(source) = &seat.resume {
        if seat.plan_expired {
            return plan_expired(state, id, fx);
        }
        match outcome_of(op, |cmd| matches!(cmd, Cmd::PrepareResume { .. })) {
            None => {
                op.send(Cmd::PrepareResume { start: seat.start.clone(), workspace, pane: seat.pane, source: source.clone(), draft: seat.draft.clone() });
                return;
            }
            Some(None) => return,
            Some(Some(outcome)) => {
                if let Some(refusal) = refused(outcome) {
                    answer_op(op, fx, Answer::refused(refusal));
                    finish(state, id);
                    return;
                }
            }
        }
    }
    match outcome_of(op, |cmd| matches!(cmd, Cmd::AddPane { .. })) {
        None => {
            op.send(Cmd::AddPane { start: seat.start.clone(), workspace, team: seat.team.clone(), pane: seat.pane, draft: seat.draft.clone(), assignment_uuid: seat.assignment_uuid.clone() });
        }
        Some(None) => {}
        Some(Some(outcome)) => {
            if let Some(refusal) = refused(outcome) {
                if op.ask.is_some() && seat.resume.is_some() {
                    // The plan built for it has nowhere to run.
                    op.send(Cmd::Retire { workspace, pane: seat.pane, expected_open: None });
                }
                answer_op(op, fx, Answer::refused(refusal));
            } else if op.ask.is_some() {
                seat_pane(&mut state.world, workspace, seat.team.clone(), seat.pane, outcome, seat.start.as_deref());
                answer_op(op, fx, Answer::Accepted { op: id, minted: Minted { panes: vec![seat.pane], ..Minted::default() } });
            }
            if state.ops[&id].all_settled(saved) {
                finish(state, id);
            }
        }
    }
}

pub fn advance_relocate(state: &mut State, id: OpId, fx: &mut Fx) {
    let saved = state.saved;
    let op = state.ops.get_mut(&id).expect("the op");
    let workspace = op.workspace.clone();
    let Kind::Relocate(relocate) = &op.kind else { return };
    let relocate = relocate.clone();
    match outcome_of(op, |cmd| matches!(cmd, Cmd::MovePane { .. })) {
        None => {
            op.send(Cmd::MovePane {
                workspace,
                pane: relocate.pane,
                to: relocate.to.clone(),
                assignment_uuid: relocate.assignment_uuid.clone(),
                role: relocate.role.clone(),
            });
        }
        Some(None) => {}
        Some(Some(outcome)) => {
            let revision = outcome.revision();
            if let Some(refusal) = refused(outcome) {
                answer_op(op, fx, Answer::refused(refusal));
            } else if op.ask.is_some() {
                answer_op(op, fx, Answer::Accepted { op: id, minted: Minted::default() });
                let start = state.world.team_cwd(&relocate.to);
                if let Some(row) = state.world.panes.get_mut(&relocate.pane) {
                    row.start = start;
                    row.team = relocate.to.clone();
                }
                // A new conversation there: the pane rises by this same ask.
                super::capture::wake_moved(state, &workspace, &relocate, id, revision, fx);
            }
            if state.ops[&id].all_settled(saved) {
                finish(state, id);
            }
        }
    }
}

/// Restore and resume: one deck command; the world follows once it is on disk.
pub fn advance_flag(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = &state.ops[&id];
    if matches!(op.kind, Kind::Restore) && op.sent.is_empty() {
        // Clearing the marker before the old journal entry is gone would
        // let the next boot replay the archive over a saved restore.
        let archive = state.ops.values().find(|other| other.workspace == op.workspace
            && other.teardown().is_some_and(|t| t.phase == super::TearPhase::Abandoned));
        if let Some(archive) = archive {
            if archive.owed {
                answer_op(state.ops.get_mut(&id).expect("the restore"), fx, Answer::refused(Refusal::JournalStuck));
                finish(state, id);
            }
            return;
        }
        let op = state.ops.get_mut(&id).expect("the restore");
        op.send(Cmd::ClearArchived { workspace: op.workspace.clone() });
        answer_op(op, fx, Answer::Accepted { op: id, minted: Minted::default() });
        return;
    }
    if !op.all_settled(state.saved) {
        return;
    }
    let rejected = op.sent.iter().any(|sent| sent.rejected().is_some());
    let workspace = op.workspace.clone();
    if !rejected {
        match &op.kind {
            Kind::Restore => {
                if let Some(ws) = state.world.workspaces.get_mut(&workspace) {
                    ws.archived = false;
                }
            }
            Kind::Resume { pane } => {
                if let Some(row) = state.world.panes.get_mut(pane) {
                    row.suspended = false;
                }
            }
            _ => {}
        }
    }
    if matches!(state.ops[&id].kind, Kind::Resume { .. }) {
        super::start::resumed(state, RunId(id), rejected);
    }
    finish(state, id);
}

// ---------------------------------------------------------------- the fork

fn fork_mut(op: &mut Op) -> Option<&mut Fork> {
    match &mut op.kind {
        Kind::Fork(fork) => Some(&mut **fork),
        _ => None,
    }
}

pub fn fork_deadline(state: &mut State, id: OpId) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    let workspace = op.workspace.clone();
    let Some(fork) = fork_mut(op) else { return };
    if fork.stage != ForkStage::Forking || fork.expired {
        return;
    }
    fork.expired = true;
    fork.stage = ForkStage::Undoing;
    let _ = workspace;
    op.send(Cmd::DropBuild { op: id });
}

pub fn fork_step_done(fork: &mut Fork, step: Step, result: StepResult, fx: &mut Fx, id: OpId) {
    if fork.failed || fork.done.contains(&step) { return }
    if step != Step::Discard {
        if fork.undo_protected.as_ref().is_none_or(|(active, _)| active != &step) { return }
        fork.undo_protected = None;
    }
    match result {
        Ok(()) => fork.done.push(step),
        Err(reason) => {
            fx.warn(Warning::StepFailed { op: id, step, reason });
            fork.failed = true;
        }
    }
}

/// The folder the fork carries the conversation into: the worktree its new
/// team's ticket makes, or else its team's own folder — an existing team's,
/// or a new team's placed on the root or on a folder that is there.
fn fork_cwd(state: &State, fork: &Fork) -> Option<Dir> {
    match fork.create.as_ref().and_then(|create| create.ticket.as_ref()) {
        Some(ticket) => Some(ticket.path.clone()),
        None => fork.team.as_ref().and_then(|team| state.world.team_cwd(team)),
    }
}

/// The live sessions in the fork's own checkout, its pane's aside — what the
/// hook started there. They stop before the checkout goes.
fn fork_folder_sessions(state: &State, fork: &Fork) -> Vec<SessionId> {
    // No hook of the previous launch owns a current session.
    if !fork.hook_sent { return Vec::new() }
    let Some(ticket) = fork.create.as_ref().and_then(|create| create.ticket.as_ref()) else { return Vec::new() };
    state
        .sessions
        .open()
        .iter()
        .filter(|(_, row)| row.dir.as_ref() == Some(&ticket.path) && row.owner.pane() != Some(fork.pane))
        .map(|(&session, _)| session)
        .collect()
}

/// The fork's checkout may go: nothing runs in it, and every launch admitted
/// into it is settled at the start boundary — its own, or another's.
fn fork_folder_quiet(state: &State, fork: &Fork) -> bool {
    let Some(ticket) = fork.create.as_ref().and_then(|create| create.ticket.as_ref()) else { return true };
    let elsewhere = |attempt: &AttemptId| !fork.boundary.taken.contains(attempt) && !fork.boundary.started.contains(attempt);
    let others = state.attempts.iter().any(|(attempt, row)| row.dir.as_ref() == Some(&ticket.path) && elsewhere(attempt));
    let writing = state.writers.values().any(|write| write.dir.as_ref() == Some(&ticket.path));
    fork_folder_sessions(state, fork).is_empty() && fork.boundary.settled(&state.attempts) && !others && !writing
}

/// The launches admitted into a fork's checkout before it was taken back
/// go to its start boundary: cancelled there, or awaited and stopped.
fn take_to_boundary(state: &mut State, id: OpId) {
    let State { ops, attempts, .. } = state;
    let Some(fork) = ops.get_mut(&id).and_then(fork_mut) else { return };
    if !fork.hook_sent { return }
    let Some(path) = fork.create.as_ref().and_then(|create| create.ticket.as_ref()).map(|ticket| ticket.path.clone()) else { return };
    fork.boundary.take(attempts, id, |row| row.dir.as_ref() == Some(&path));
}

/// The pane's launch is still alive, or about to be.
fn fork_pane_busy(state: &State, pane: PaneId) -> bool {
    state.sessions.on(pane).is_some()
        || state.attempts.values().any(|attempt| attempt.owner.pane() == Some(pane))
}

pub fn advance_fork(state: &mut State, id: OpId, fx: &mut Fx) {
    let saved = state.saved;
    let stage = match &state.ops[&id].kind {
        Kind::Fork(fork) => fork.stage,
        _ => return,
    };
    match stage {
        ForkStage::Placing => {
            if let Some(refusal) = place(state, id) {
                let op = state.ops.get_mut(&id).expect("the op");
                answer_op(op, fx, Answer::refused(refusal));
                state.ops.remove(&id);
                return;
            }
            let op = state.ops.get_mut(&id).expect("the op");
            let Some(fork) = fork_mut(op) else { return };
            if fork.create.as_ref().is_some_and(|create| !create.worktree()) {
                fork.stage = ForkStage::Journaling;
            }
        }
        ForkStage::Journaling => {
            if durable(id, &state.ops[&id], state.saved) {
                let op = state.ops.get_mut(&id).expect("the op");
                let Some(fork) = fork_mut(op) else { return };
                fork.stage = if fork.create.is_some() { ForkStage::Making } else { ForkStage::Forking };
            }
        }
        ForkStage::RollingBack => {}
        ForkStage::Making => make_fork_team(state, id, fx),
        ForkStage::Forking => {
            let cwd = {
                let Kind::Fork(fork) = &state.ops[&id].kind else { return };
                fork_cwd(state, fork)
            };
            let op = state.ops.get_mut(&id).expect("the op");
            let workspace = op.workspace.clone();
            let outcome = outcome_of(op, |cmd| matches!(cmd, Cmd::Fork { .. })).map(|outcome| outcome.cloned());
            let Some(fork) = fork_mut(op) else { return };
            match outcome {
                None => {
                    let Some(cwd) = cwd else { return };
                    fork.hook_sent = true;
                    let (pane, source, draft) = (fork.pane, fork.source.clone(), fork.draft.clone());
                    op.send(Cmd::Fork { workspace, pane, source, cwd, draft });
                }
                Some(None) => {}
                Some(Some(Outcome::Forked { discard })) => {
                    fork.discard = Some(discard);
                    fork.stage = ForkStage::Adding;
                }
                Some(Some(outcome)) => {
                    // A step that answered with no conversation carried
                    // refused it, in its own kind, or did not finish it.
                    let refusal = refused(&outcome).unwrap_or(Refusal::ForkUnfinished);
                    fork.stage = ForkStage::Undoing;
                    answer_op(op, fx, Answer::refused(refusal));
                }
            }
        }
        ForkStage::Adding => {
            // The hook's result — what to remove if the fork does not
            // finish — reaches the journal before the pane does.
            let written = state.ops[&id].book.as_ref().and_then(|book| book.written.as_ref());
            if !written.is_some_and(|entry| matches!(&entry.work, Work::Fork { discard: Some(_), .. })) {
                return;
            }
            add_fork_pane(state, id, fx);
        }
        ForkStage::Binding => {
            let op = state.ops.get_mut(&id).expect("the op");
            let workspace = op.workspace.clone();
            let Some(fork) = fork_mut(op) else { return };
            let pane = fork.pane;
            match outcome_of(op, |cmd| matches!(cmd, Cmd::ReportBinding { .. })).map(|outcome| outcome.cloned()) {
                None => {
                    op.send(Cmd::ReportBinding { workspace, pane, op: id });
                }
                Some(Some(Outcome::Applied { .. } | Outcome::Unchanged { .. })) => {
                    if let Some(fork) = fork_mut(op) {
                        fork.stage = ForkStage::Finishing;
                    }
                }
                Some(Some(_)) => {
                    if let Some(fork) = fork_mut(op) {
                        fork.stage = ForkStage::Undoing;
                    }
                }
                Some(None) => {
                    // Whichever comes first decides: the session's end before
                    // the binding is a fork that did not finish — and so is
                    // its pane taken by a teardown, whose stop may come
                    // before any session does: a launch cancelled at the
                    // start boundary makes none, and no binding ever comes.
                    let ended = state.sessions.had_exit(pane);
                    let live = state.sessions.on(pane).is_some();
                    let taken = taken_by_teardown(state, pane);
                    if (ended && !live) || taken.is_some() {
                        let op = state.ops.get_mut(&id).expect("the op");
                        if let Some(fork) = fork_mut(op) {
                            fork.stage = ForkStage::Undoing;
                            fork.hand_over(taken);
                        }
                    }
                }
            }
        }
        ForkStage::Finishing => {
            let op = &state.ops[&id];
            let Kind::Fork(fork) = &op.kind else { return };
            let scaffolding = fork.discard.as_ref().is_none_or(|discard| discard.once_started.is_empty());
            if (scaffolding || fork.done.contains(&Step::Discard) || fork.failed) && op.all_settled(saved) {
                finish(state, id);
            }
        }
        ForkStage::Undoing => {
            // Its hook still out past its deadline: a Close that takes its
            // pane takes its checkout, as one that takes a binding fork does.
            let Kind::Fork(fork) = &state.ops[&id].kind else { return };
            if fork.hook_outstanding() {
                let taken = taken_by_teardown(state, fork.pane);
                if let Some(fork) = state.ops.get_mut(&id).and_then(fork_mut) {
                    fork.hand_over(taken);
                }
            }
            undo_fork(state, id, fx)
        }
    }
}

fn make_fork_team(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = state.ops.get_mut(&id).expect("the op");
    let workspace = op.workspace.clone();
    let Some(fork) = fork_mut(op) else { return };
    let Some(create) = fork.create.clone() else { return };
    let pane = fork.pane;
    let draft = fork.draft.clone();
    let assignment_uuid = fork.assignment_uuid.clone();
    match outcome_of(op, |cmd| matches!(cmd, Cmd::AddTeam { .. })).map(|outcome| outcome.cloned()) {
        None => {
            let Some(place) = team_place(state, &workspace, &create, id) else { return workspace_gone(state, id, fx) };
            let op = state.ops.get_mut(&id).expect("the op");
            op.send(Cmd::AddTeam {
                workspace,
                team: create.team.clone(),
                draft: create.draft.clone(),
                place,
                members: vec![Member { pane, draft, assignment_uuid }],
            });
        }
        Some(None) => {}
        Some(Some(outcome)) => {
            if let Some(refusal) = refused(&outcome) {
                answer_op(op, fx, Answer::refused(refusal));
                if let Some(fork) = fork_mut(op) {
                    // The deck rejected these rows before Git was called.
                    fork.create = None;
                    fork.stage = ForkStage::Undoing;
                }
                return;
            }
            if op.ask.is_some() {
                let Some(at) = made_team_at(state, &workspace, &create, id) else { return workspace_gone(state, id, fx) };
                let minted = Minted { team: Some(create.team.clone()), panes: vec![pane], ..Minted::default() };
                let op = state.ops.get_mut(&id).expect("the op");
                answer_op(op, fx, Answer::Accepted { op: id, minted });
                let protected = create.protection(state, id);
                state.world.teams.insert(create.team.clone(), Team { workspace: workspace.clone(), at, common: create.common() });
                seat_pane(&mut state.world, workspace, create.team.clone(), pane, &outcome, None);
                let op = state.ops.get_mut(&id).expect("the op");
                let Some(fork) = fork_mut(op) else { return };
                fork.added = true;
                match fork.create.as_mut() {
                    Some(create) if create.worktree() => {
                        create.protected = Some(protected);
                        create.stage = CreateStage::Creating;
                    }
                    _ => fork.stage = ForkStage::Forking,
                }
                return;
            }
            let Some(fork) = fork_mut(op) else { return };
            if fork.create.as_ref().is_some_and(|create| create.created) {
                fork.stage = ForkStage::Forking;
            }
        }
    }
}

fn add_fork_pane(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = state.ops.get_mut(&id).expect("the op");
    let workspace = op.workspace.clone();
    let Some(fork) = fork_mut(op) else { return };
    let (team, pane, draft) = (fork.team.clone(), fork.pane, fork.draft.clone());
    let assignment_uuid = fork.assignment_uuid.clone();
    if let Some(create) = fork.create.clone() {
        // Its team was made for it: the pane is there; the team now runs.
        match outcome_of(op, |cmd| matches!(cmd, Cmd::SettleTeam { .. })).map(|outcome| outcome.cloned()) {
            None => {
                let (cwd, branch, source) = match create.ticket {
                    Some(ticket) => {
                        let source = state.world.workspaces.get(&workspace).and_then(|ws| made_source(ws, &ticket));
                        (ticket.path, Some(ticket.branch), source)
                    }
                    None => match create.site.as_ref().and_then(|site| attached_folder(state, &workspace, site)) {
                        Some((cwd, source)) => (cwd, None, Some(source)),
                        None => return workspace_gone(state, id, fx),
                    },
                };
                let op = state.ops.get_mut(&id).expect("the op");
                op.send(Cmd::SettleTeam { workspace, team: create.team, cwd, branch, source });
            }
            Some(None) => {}
            Some(Some(_)) => {
                if let Some(fork) = fork_mut(op) {
                    fork.stage = ForkStage::Binding;
                }
            }
        }
        return;
    }
    // Only a fork restored after its pane went knows no team, and it is only
    // ever taken back: it sends no AddPane.
    let Some(landing) = team else {
        answer_op(op, fx, Answer::refused(Refusal::NotFound));
        if let Some(fork) = fork_mut(op) {
            fork.stage = ForkStage::Undoing;
        }
        return;
    };
    match outcome_of(op, |cmd| matches!(cmd, Cmd::AddPane { .. })).map(|outcome| outcome.cloned()) {
        None => {
            op.send(Cmd::AddPane { start: None, workspace, team: landing, pane, draft, assignment_uuid });
        }
        Some(None) => {}
        Some(Some(outcome)) => {
            if let Some(refusal) = refused(&outcome) {
                answer_op(op, fx, Answer::refused(refusal));
                if let Some(fork) = fork_mut(op) {
                    fork.stage = ForkStage::Undoing;
                }
                return;
            }
            answer_op(op, fx, Answer::Accepted { op: id, minted: Minted { panes: vec![pane], ..Minted::default() } });
            seat_pane(&mut state.world, workspace, landing, pane, &outcome, None);
            let op = state.ops.get_mut(&id).expect("the op");
            if let Some(fork) = fork_mut(op) {
                fork.added = true;
                fork.stage = ForkStage::Binding;
            }
        }
    }
}

/// The fork's hook is done with, both ways: its call has ended and its
/// answer is in — the two arrive apart, in either order, and a late answer
/// carries the lists of what it made.
fn hook_settled(op: &Op, fork: &Fork) -> bool {
    !fork.hook_sent || (fork.hook_ended && outcome_of(op, |cmd| matches!(cmd, Cmd::Fork { .. })).flatten().is_some())
}

/// The panes a fork taken back removes: its own, and — when the rows of the
/// team made for it go — every member that team took before the fork was
/// bound, for the deck removes the team whole. None lands on it now until
/// then; a fork restored from a build that let them in may find some.
fn undone_panes(state: &State, fork: &Fork, made_team: Option<&TeamId>) -> Vec<PaneId> {
    let mut panes = vec![fork.pane];
    if let Some(team) = made_team.filter(|_| fork.added) {
        panes.extend(state.world.members(team).into_iter().filter(|&pane| pane != fork.pane));
    }
    panes
}

/// A fork that did not finish takes back all it made, once its hook has
/// really ended and nothing of its launch runs: both discard lists, the
/// worktree of the team made for it, its rows on the deck — and with the
/// team made for it, every member that team took before the fork was bound.
fn undo_fork(state: &mut State, id: OpId, fx: &mut Fx) {
    let saved = state.saved;
    take_to_boundary(state, id);
    let op = state.ops.get_mut(&id).expect("the op");
    let workspace = op.workspace.clone();
    // The hook's own result, late — after its deadline turned the fork back:
    // what it made is still to be taken back, its lists to the journal first.
    let late = match outcome_of(op, |cmd| matches!(cmd, Cmd::Fork { .. })) {
        Some(Some(Outcome::Forked { discard })) => Some(discard.clone()),
        _ => None,
    };
    let Some(fork) = fork_mut(op) else { return };
    if fork.discard.is_none() {
        fork.discard = late;
    }
    let fork = fork.clone();
    answer_op(op, fx, Answer::refused(if fork.expired { Refusal::ForkStepExpired } else { Refusal::ForkUnfinished }));
    if !hook_settled(&state.ops[&id], &fork) || fork_pane_busy(state, fork.pane) {
        return;
    }
    let made_team = fork.create.as_ref().filter(|create| create.ticket.is_some() || fork.added).map(|create| create.team.clone());
    // What the page holds of a pane ends with its launch, as every way a
    // pane leaves retires it and lets it go: the plan its hook built, what
    // its process said, and the slot its process held. Keyed on the hook —
    // a fork restored at boot has panes of a past launch, nothing in this
    // one holds them — and, for its own pane's plan, not on the rows: a fork
    // whose add was refused has none, and a plan all the same. Sent past the
    // gate above, so no build still running can put the plan back and no
    // process of the pane runs in the slot let go of.
    if fork.hook_sent {
        let op = state.ops.get_mut(&id).expect("the op");
        op.send_once(Cmd::Retire { workspace: workspace.clone(), pane: fork.pane, expected_open: None });
    }
    // Its rows on the deck go: its pane's, or the team made for it whole.
    let leaving = undone_panes(state, &fork, made_team.as_ref());
    if fork.added {
        let op = state.ops.get_mut(&id).expect("the op");
        op.send_once(match &made_team {
            Some(team) => Cmd::RemoveTeam { workspace: workspace.clone(), team: team.clone() },
            None => Cmd::RemovePane { workspace: workspace.clone(), pane: fork.pane },
        });
        state.forgotten.panes.extend(leaving.iter().copied());
        if let Some(team) = &made_team {
            state.forgotten.teams.insert(team.clone());
        }
    }
    if !super::rows::saved(&state.ops[&id], saved) {
        return;
    }
    if fork.added {
        // Each pane whose rows go is let go of — the page leases a pane only
        // once its rows are on, and the pane leaves: nothing replaces its
        // process — and a member is retired as the fork's own pane was
        // above. Each once nothing of its launch runs: the fork's own pane
        // past the gate above; a member once the stop that forgetting its
        // team brings is over, a step later.
        if fork.hook_sent {
            for &pane in &leaving {
                if fork_pane_busy(state, pane) {
                    continue;
                }
                let op = state.ops.get_mut(&id).expect("the op");
                op.send_once(Cmd::Retire { workspace: workspace.clone(), pane, expected_open: None });
                op.send_once(Cmd::Release { workspace: workspace.clone(), pane, in_place: false, expected_open: None });
            }
        }
    }
    if !fork.failed && fork.undo_protected.is_none() && (fork.discard.is_none() || fork.done.contains(&Step::Discard))
        && durable(id, &state.ops[&id], saved) && fork_folder_quiet(state, &fork)
    {
        if let Some((create, step)) = fork.create.as_ref().filter(|c| !c.abandoned).and_then(|c| {
            c.undo_steps().into_iter().find(|step| !fork.done.contains(step)).map(|step| (c, step))
        }) {
            let protected = super::managed::protection(state, id, [create.team.clone()].into(), [fork.pane].into());
            state.ops.get_mut(&id).and_then(fork_mut).expect("undoing fork").undo_protected = Some((step, protected));
        }
    }
    let steps_done = undo_steps(&fork).iter().all(|step| fork.done.contains(step)) || fork.failed;
    // Its binding report is no longer waited for: a launch cancelled at the
    // start boundary is never bound, and a binding that comes late changes
    // nothing of a fork taken back.
    let settled = state.ops[&id].sent.iter().filter(|sent| !matches!(sent.cmd, Cmd::ReportBinding { .. })).all(|sent| sent.settled(saved));
    // Nor does it end while a pane it removes still runs: that pane is let
    // go of only once its launch is over.
    let quiet = leaving.iter().all(|&pane| !fork_pane_busy(state, pane));
    if !steps_done || !settled || !quiet {
        return;
    }
    if fork.failed {
        if !durable(id, &state.ops[&id], saved) { return }
        state.ops.get_mut(&id).expect("the op").owed = true;
        // A Git failure leaves the ticket in the journal. The deck already
        // removed the team and its panes, so the world must forget them too.
        if !fork.only_git_failed() { return }
    }
    for pane in &leaving {
        state.world.panes.remove(pane);
        state.assignments.remove(pane);
    }
    if let Some(team) = made_team {
        state.world.teams.remove(&team);
    }
    if !fork.failed { finish(state, id); }
}

fn undo_steps(fork: &Fork) -> Vec<Step> {
    let mut steps = Vec::new();
    if fork.discard.is_some() {
        steps.push(Step::Discard);
    }
    // What the team made for it made goes as a creation's does — the
    // checkout, then the branch born with it — unless a Close took it over:
    // then it is the Close's, by its consent.
    if let Some(create) = fork.create.as_ref().filter(|create| !create.abandoned) {
        steps.extend(create.undo_steps());
    }
    steps
}

/// A teardown that has a pane in hand: whose it is, and whether it is a
/// Close — the one kind whose consent decides the folders it ends.
#[derive(Clone, Copy)]
struct Taken {
    by: OpId,
    close: bool,
}

/// The teardown under way, if any, that takes `pane` down, ending a fork
/// waiting on it ([`super::Teardown::ends_forks`]).
fn taken_by_teardown(state: &State, pane: PaneId) -> Option<Taken> {
    state.ops.iter().find_map(|(&by, op)| {
        let teardown = op.teardown()?;
        let takes = teardown.phase != super::TearPhase::Abandoned && teardown.ends_forks() && teardown.panes.contains(&pane);
        takes.then_some(Taken { by, close: teardown.is_close() })
    })
}

/// A fork over one of these panes is still under way — neither ended nor
/// owed to the next launch. A teardown of its pane waits for it: the fork
/// takes back what it made only once its pane is quiet, and the teardown's
/// rows and removals must not outlive it. Not one whose hook is still out
/// past its deadline: that one is taken over, and waits for its hook alone.
pub fn fork_alive_over(state: &State, except: OpId, panes: &[PaneId]) -> bool {
    state.ops.iter().any(|(&id, op)| id != except && !op.owed && matches!(&op.kind, Kind::Fork(fork) if panes.contains(&fork.pane) && !fork.hook_outstanding()))
}

pub fn work_fork(state: &State, id: OpId, op: &Op, fork: &Fork, mut owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    if let Some(create) = &fork.create {
        owed = work_create(state, id, op, create, owed);
    }
    match fork.stage {
        ForkStage::Forking if fork.hook_sent && !fork.expired => {
            owed = owed.after(HOOK_DEADLINE, Event::Timer(Timer::Fork { op: id }));
        }
        ForkStage::Finishing => {
            if let Some(discard) = &fork.discard {
                if !discard.once_started.is_empty() && !fork.done.contains(&Step::Discard) && !fork.failed {
                    let how = Clean::Discard { plugin: discard.plugin.clone(), paths: discard.once_started.clone() };
                    owed = owed.run(Effect::Clean { op: id, step: Step::Discard, how });
                }
            }
        }
        ForkStage::Undoing => {
            // The launches it took over are cancelled at the boundary at once.
            owed = fork.boundary.work(id, owed);
            let quiet = hook_settled(op, fork) && !fork_pane_busy(state, fork.pane);
            if quiet && !fork.failed {
                // What the hook started in the checkout stops before anything
                // of it goes; the scope keeps anything new from starting there.
                for session in fork_folder_sessions(state, fork) {
                    owed = owed.run(Effect::Stop { session });
                }
                if !super::rows::saved(op, state.saved) {
                    return owed;
                }
                let recorded = op.book.as_ref().and_then(|book| book.written.as_ref()).is_some_and(|entry| matches!(&entry.work, Work::Fork { discard: Some(_), .. }));
                let discarded = fork.discard.is_none() || fork.done.contains(&Step::Discard);
                let folder_quiet = fork_folder_quiet(state, fork);
                for step in undo_steps(fork) {
                    if fork.done.contains(&step) {
                        continue;
                    }
                    let how = match &step {
                        Step::Discard => {
                            // The lists reach the journal before anything goes,
                            // and nothing of the hook runs while they go.
                            if !recorded || !folder_quiet {
                                continue;
                            }
                            let discard = fork.discard.as_ref().expect("a discard");
                            let paths = discard.once_started.iter().chain(&discard.if_never_started).cloned().collect();
                            Clean::Discard { plugin: discard.plugin.clone(), paths }
                        }
                        Step::Checkout { .. } | Step::Branch { .. } => {
                            if !discarded || !folder_quiet || !durable(id, op, state.saved) { continue }
                            let Some(create) = &fork.create else { continue };
                            let Some(ticket) = &create.ticket else { continue };
                            let checkout = Step::Checkout { path: ticket.path.clone() };
                            let Some((_, protected)) = fork.undo_protected.as_ref().filter(|(active, _)| active == &step) else { continue };
                            let protected = protected.clone();
                            let ticket = Box::new(ticket.clone());
                            if step == checkout {
                                Clean::Checkout { ticket, protected }
                            } else if fork.done.contains(&checkout) {
                                Clean::BranchAt { ticket, protected }
                            } else {
                                continue;
                            }
                        }
                        _ => continue,
                    };
                    owed = owed.run(Effect::Clean { op: id, step, how });
                }
            }
        }
        _ => {}
    }
    owed
}
