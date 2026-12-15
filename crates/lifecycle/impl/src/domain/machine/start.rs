//! Bringing panes up. The page hands the machine its facts about each pane —
//! its marker, its slot, the folder it would run in — as whole numbered sets;
//! the machine keeps a row only for a pane owed a start, with a step out, or
//! with a write still to see in the facts: its attempt, what it is owed, its
//! one step. Everything else is read again on each pass, by one rule,
//! [`decide`].
//!
//! A handshake that brings no facts leaves all of this off: the page starts
//! its panes by the older protocol.

use super::snapshot::{pane_phase, team_phase, workspace_phase, PanePhase, TeamPhase, WorkspacePhase};
use super::{launch, Fx, Kind, LaunchOwner, Op, Sent, State};
use crate::domain::command::{Cmd, Outcome, Revision, StartTarget, WakeEdit};
use crate::domain::dir::Dir;
use crate::domain::ids::{AskId, CommandId, OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::model::{Answer, Minted, Refusal, RestartMode, RunId, SessionKey, StartIdle, WakeOrigin};
use crate::domain::world::TeamAt;
use keepdeck_lifecycle_api::SessionId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

/// One whole set of the page's facts about its panes. Numbered: a set no
/// newer than the last one taken changes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct StartFacts {
    pub seq: u32,
    /// The deck's revision the set was read at.
    pub deck_rev: Revision,
    /// The workspace on screen.
    pub active: Option<WorkspaceId>,
    /// The agents' catalog is read: an agent missing from it is unavailable.
    pub catalog_ready: bool,
    /// What a plan's build needs of the app is there.
    pub context_ready: bool,
    /// The launch policy: a pane coming back by a launch's restore stays down.
    pub park_on_launch: bool,
    pub panes: BTreeMap<PaneId, StartPane>,
}

/// One pane, as the page has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct StartPane {
    pub workspace: WorkspaceId,
    /// Which instance of its workspace the page holds: one closed and made
    /// again is another.
    pub instance: String,
    pub team: TeamId,
    pub agent: String,
    /// Its agent is in the catalog.
    pub available: bool,
    pub remote: bool,
    /// The folder it runs in; none while the page cannot say.
    pub cwd: Option<Dir>,
    pub idle: StartIdle,
    /// The conversation it would come back to.
    pub conversation: Option<SessionKey>,
    /// Moves with whatever its plan is built from.
    pub input: u32,
    /// Moves with whatever its first size is measured from.
    pub size_epoch: u32,
    /// The command whose plan for it the page holds ready.
    pub plan: Option<CommandId>,
    pub slot: Slot,
}

/// The pane's process, as the page holds it: none, or the one handed to the
/// terminal by the command `open`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Slot {
    Empty,
    /// Handed over, no session yet.
    Starting { open: CommandId },
    Live { open: CommandId, session: SessionId },
    Exited { open: CommandId, session: Option<SessionId> },
    Failed { open: CommandId },
}

/// What the machine keeps of bringing panes up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Starts {
    /// The last set taken; none when the handshake brought none.
    pub facts: Option<StartFacts>,
    pub rows: BTreeMap<PaneId, StartRow>,
}

/// One pane on its way up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartRow {
    pub run: RunId,
    pub debt: Option<Debt>,
    /// The step out, by its operation: one at a time.
    pub step: Option<OpId>,
    /// The number of the facts the last step was decided on.
    pub asked_at: u32,
    /// A change of the marker the deck took and the facts do not show yet.
    pub pending_edit: Option<WakeEdit>,
    /// The deck's revision that has this row's last write — a seat, a change
    /// of the marker: facts read before it say nothing of the pane yet.
    pub need_rev: Option<Revision>,
    /// A step refused on the facts of its time: nothing is asked again before
    /// a set numbered this or later.
    pub wait_seq: Option<u32>,
}

/// Why a pane is owed a start where it would wait otherwise: off screen, a
/// pane comes up only for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Debt {
    /// An operation seated it: a new member, or one brought back.
    Seated,
    /// The person asked for it by name.
    Manual,
    /// The restart `by` stopped it to bring it back.
    Restart { by: OpId, mode: RestartMode },
}

/// Why a pane is not starting now, first cause first. The same order for
/// what the machine does and for what the page is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The handshake brought no facts.
    Disabled,
    Barrier,
    SessionsDown,
    /// The facts have not caught up: with the world, or with a write.
    Facts,
    /// The workspace on screen is not the machine's yet.
    Active,
    Context,
    Catalog,
    Gone,
    Archived,
    Leaving,
    Suspending,
    Suspended,
    Restarting,
    Restoring,
    Creating,
    ProvisionFailed,
    /// Its team has no folder, or the page places it elsewhere.
    Placement,
    AgentUnavailable,
    Parked,
    /// Coming back by a launch's restore, which the policy holds down.
    PolicyPark,
    /// Off screen, owed nothing.
    Inactive,
    Starting,
    Running,
    Exited,
    Failed,
    /// A session of it is still alive, or a launch of it admitted.
    Busy,
    InFlight,
    Ready,
}

/// The one thing to do for a pane now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextStart {
    Wait,
    SetWake(WakeEdit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub cause: Cause,
    pub next: NextStart,
}

fn wait(cause: Cause) -> Decision {
    Decision { cause, next: NextStart::Wait }
}

impl StartRow {
    fn new(run: RunId, debt: Option<Debt>) -> StartRow {
        StartRow { run, debt, step: None, asked_at: 0, pending_edit: None, need_rev: None, wait_seq: None }
    }

    /// The facts are behind this row: a write it made, or a refusal it met.
    fn ahead_of(&self, facts: &StartFacts, pane: PaneId) -> bool {
        !self.written(facts, pane) || self.wait_seq.is_some_and(|seq| facts.seq < seq)
    }

    /// The facts have caught up with its last write: read at or past the
    /// revision that has it, and — a change of the marker the deck named no
    /// revision for — showing it. Past that revision, a marker that reads
    /// otherwise was changed again since: the facts stand.
    fn written(&self, facts: &StartFacts, pane: PaneId) -> bool {
        match (self.need_rev, self.pending_edit) {
            (Some(revision), _) => facts.deck_rev >= revision,
            (None, Some(edit)) => facts.panes.get(&pane).is_some_and(|fact| shows(&fact.idle, edit)),
            (None, None) => true,
        }
    }

    /// Nothing left: owed nothing, nothing out, nothing to see.
    fn spent(&self) -> bool {
        self.debt.is_none() && self.step.is_none() && self.pending_edit.is_none() && self.wait_seq.is_none()
    }

    /// The step out, or else the attempt: what an ask joining it is told.
    fn joined(&self) -> OpId {
        self.step.unwrap_or(self.run.0)
    }
}

/// The marker reads as `edit` left it.
fn shows(idle: &StartIdle, edit: WakeEdit) -> bool {
    match edit {
        WakeEdit::BeginManual => matches!(idle, StartIdle::Waking { origin: WakeOrigin::Manual, .. }),
        WakeEdit::Park => *idle == StartIdle::Parked,
    }
}

/// Where a pane stands on its way up, and the one thing to do for it now —
/// read from the facts, the world and its row alone, so the same state
/// always says the same.
pub fn decide(state: &State, pane: PaneId) -> Decision {
    judge(state, pane, state.starts.rows.get(&pane))
}

/// [`decide`] for the pane as `row` would leave it.
fn judge(state: &State, pane: PaneId, row: Option<&StartRow>) -> Decision {
    let Some(facts) = &state.starts.facts else { return wait(Cause::Disabled) };
    if !state.open() {
        return wait(Cause::Barrier);
    }
    if state.sessions_down {
        return wait(Cause::SessionsDown);
    }
    let world = state.world.panes.get(&pane);
    let fact = facts.panes.get(&pane);
    // One side has the pane and the other not yet, and it is not gone: an
    // insertion the facts have not shown, or one the world has not taken.
    let unseen = world.is_some() != fact.is_some() && !gone(state, facts, pane);
    if unseen || row.is_some_and(|row| row.ahead_of(facts, pane)) {
        return wait(Cause::Facts);
    }
    if !facts.active.as_ref().is_some_and(|active| state.world.workspaces.contains_key(active)) {
        return wait(Cause::Active);
    }
    if !facts.context_ready {
        return wait(Cause::Context);
    }
    if !facts.catalog_ready {
        return wait(Cause::Catalog);
    }
    let (Some(world), Some(fact)) = (world, fact) else { return wait(Cause::Gone) };
    let workspace = workspace_phase(state, &world.workspace);
    match workspace {
        Some(WorkspacePhase::Archiving | WorkspacePhase::Archived) => return wait(Cause::Archived),
        Some(WorkspacePhase::Closing) => return wait(Cause::Leaving),
        Some(WorkspacePhase::Live | WorkspacePhase::Restoring) | None => {}
    }
    match pane_phase(state, &pane) {
        Some(PanePhase::Leaving) => return wait(Cause::Leaving),
        Some(PanePhase::Suspending) => return wait(Cause::Suspending),
        Some(PanePhase::Suspended) => return wait(Cause::Suspended),
        Some(PanePhase::Restarting) => return wait(Cause::Restarting),
        Some(PanePhase::Live) | None => {}
    }
    if workspace == Some(WorkspacePhase::Restoring) {
        return wait(Cause::Restoring);
    }
    match team_phase(state, &world.team) {
        Some(TeamPhase::Creating) => return wait(Cause::Creating),
        Some(TeamPhase::Failed) => return wait(Cause::ProvisionFailed),
        Some(TeamPhase::Leaving | TeamPhase::TearingDown | TeamPhase::Owed) => return wait(Cause::Leaving),
        Some(TeamPhase::Live) | None => {}
    }
    // Where the page would run it is where the machine has it: its team's
    // folder — a remote pane's client too.
    let Some(TeamAt::Attached { cwd, .. }) = state.world.teams.get(&world.team).map(|team| &team.at) else {
        return wait(Cause::Placement);
    };
    if fact.workspace != world.workspace || fact.team != world.team || fact.cwd.as_ref() != Some(cwd) {
        return wait(Cause::Placement);
    }
    if !fact.available {
        return wait(Cause::AgentUnavailable);
    }
    let debt = row.and_then(|row| row.debt);
    let manual = debt == Some(Debt::Manual);
    // Its marker allows only the write that fits it: asked for by name, a
    // pane put down or rising on its own is marked asked for; rising on its
    // own under the policy, and owed nothing, it is put down — a restart
    // that took it over brings it up.
    let edit = match &fact.idle {
        StartIdle::Parked if manual => Some((Cause::Parked, WakeEdit::BeginManual)),
        StartIdle::Waking { origin: WakeOrigin::Restore, .. } if manual => Some((Cause::Ready, WakeEdit::BeginManual)),
        StartIdle::Parked => return wait(Cause::Parked),
        StartIdle::Suspended { .. } => return wait(Cause::Suspended),
        StartIdle::Waking { origin: WakeOrigin::Restore, .. } if facts.park_on_launch && debt.is_none() => Some((Cause::PolicyPark, WakeEdit::Park)),
        StartIdle::Ready | StartIdle::Waking { .. } => None,
    };
    let in_flight = row.is_some_and(|row| row.step.is_some());
    if let Some((cause, edit)) = edit {
        return if in_flight { wait(Cause::InFlight) } else { Decision { cause, next: NextStart::SetWake(edit) } };
    }
    let asked = row.is_some_and(|row| row.debt.is_some()) || matches!(fact.idle, StartIdle::Waking { origin: WakeOrigin::Manual, .. });
    if facts.active.as_ref() != Some(&fact.workspace) && !asked && fact.slot == Slot::Empty {
        return wait(Cause::Inactive);
    }
    match fact.slot {
        Slot::Empty => {}
        Slot::Starting { .. } => return wait(Cause::Starting),
        Slot::Live { .. } => return wait(Cause::Running),
        Slot::Exited { .. } => return wait(Cause::Exited),
        Slot::Failed { .. } => return wait(Cause::Failed),
    }
    if launch::pane_busy(state, &LaunchOwner::Pane { pane }) {
        return wait(Cause::Busy);
    }
    wait(if in_flight { Cause::InFlight } else { Cause::Ready })
}

/// The pane is gone for good: the world has let it go, and the facts no
/// longer show it — or show it, lagging, as something forgotten.
fn gone(state: &State, facts: &StartFacts, pane: PaneId) -> bool {
    !state.world.panes.contains_key(&pane)
        && facts.panes.get(&pane).is_none_or(|fact| state.forgotten.source(&fact.workspace, Some(&fact.team), Some(&pane)))
}

/// A newer whole set replaces the last one; none is taken when the handshake
/// brought none.
pub fn observe(state: &mut State, facts: StartFacts) {
    if state.starts.facts.as_ref().is_some_and(|known| facts.seq > known.seq) {
        state.starts.facts = Some(facts);
    }
}

/// One pass once the operations have moved: rows let go of a wait that is
/// over, rows with nothing left — or whose pane is gone — go, and each pane
/// whose next thing is a step gets it. Asked again of the same state, it
/// does nothing.
pub fn reconcile(state: &mut State) {
    let Some(facts) = &state.starts.facts else { return };
    let left: Vec<PaneId> = state.starts.rows.keys().copied().filter(|&pane| gone(state, facts, pane)).collect();
    let Starts { facts: Some(facts), rows } = &mut state.starts else { return };
    rows.retain(|&pane, row| {
        if row.written(facts, pane) {
            row.pending_edit = None;
            row.need_rev = None;
        }
        if row.wait_seq.is_some_and(|seq| facts.seq >= seq) {
            row.wait_seq = None;
        }
        !left.contains(&pane) && !row.spent()
    });
    let panes: BTreeSet<PaneId> = facts.panes.keys().chain(rows.keys()).copied().collect();
    for pane in panes {
        if let NextStart::SetWake(edit) = decide(state, pane).next {
            let id = state.mint_op();
            issue(state, pane, id, edit);
        }
    }
}

/// Take back a row's step: its command leaves the snapshot before its owner
/// acts on it, and an answer that comes anyway finds no step.
fn withdraw(state: &mut State, row: Option<StartRow>) {
    if let Some(step) = row.and_then(|row| row.step) {
        super::finish(state, step);
    }
}

/// Send the pane's marker change as its step `id`, addressed to the pane as
/// the facts have it now, and the marker they show expected.
fn issue(state: &mut State, pane: PaneId, id: OpId, edit: WakeEdit) {
    let Starts { facts, rows } = &mut state.starts;
    let fact = &facts.as_ref().expect("decided on facts").panes[&pane];
    let row = rows.entry(pane).or_insert_with(|| StartRow::new(RunId(id), None));
    row.step = Some(id);
    row.asked_at = facts.as_ref().expect("decided on facts").seq;
    let target = StartTarget { workspace: fact.workspace.clone(), instance: fact.instance.clone(), pane, run: row.run, input: fact.input };
    let cmd = Cmd::SetWake { target, edit, expected: fact.idle.clone() };
    let op = Op { workspace: fact.workspace.clone(), ask: None, book: None, sent: vec![Sent::new(cmd)], kind: Kind::Start { pane, run: row.run }, owed: false };
    state.ops.insert(id, op);
}

/// A step's answer, taken once: the row it is still the step of moves on —
/// a write taken waits to be seen in the facts; one refused is not asked
/// again on the facts it was decided on, and a wake it refused is dropped.
/// A step no longer its row's moves nothing.
pub fn step_answered(state: &mut State, id: OpId) {
    let Some(op) = state.ops.get(&id) else { return };
    let (Kind::Start { pane, .. }, Some(sent)) = (&op.kind, op.sent.first()) else { return };
    let (Cmd::SetWake { edit, .. }, Some(outcome)) = (&sent.cmd, &sent.outcome) else { return };
    let Some(row) = state.starts.rows.get_mut(pane).filter(|row| row.step == Some(id)) else { return };
    row.step = None;
    match outcome {
        Outcome::Applied { revision } | Outcome::Unchanged { revision } => {
            row.pending_edit = Some(*edit);
            row.need_rev = *revision;
        }
        _ => {
            row.wait_seq = Some(row.asked_at.saturating_add(1));
            if *edit == WakeEdit::BeginManual && row.debt == Some(Debt::Manual) {
                row.debt = None;
            }
        }
    }
}

/// The panes a seat's answer names, when it is a seat's: some of the ones
/// its command adds, each once (`Err`: the names that are not).
pub fn seat(cmd: &Cmd, outcome: &Outcome) -> Option<Result<Vec<PaneId>, Vec<PaneId>>> {
    let Outcome::Seated { panes, .. } = outcome else { return None };
    let added: BTreeSet<PaneId> = match cmd {
        Cmd::AddPane { pane, .. } => BTreeSet::from([*pane]),
        Cmd::AddTeam { members, .. } => members.iter().map(|member| member.pane).collect(),
        // A command that seats nobody: no seat's answer fits it.
        _ => return Some(Err(panes.clone())),
    };
    let mut named = BTreeSet::new();
    let stray: Vec<PaneId> = panes.iter().copied().filter(|pane| !added.contains(pane) || !named.insert(*pane)).collect();
    Some(if stray.is_empty() { Ok(panes.clone()) } else { Err(stray) })
}

/// Each pane a seat wrote, at `revision`, is owed its start, once: a pane
/// already on its way keeps its own attempt.
pub fn seated(state: &mut State, run: RunId, panes: Vec<PaneId>, revision: Option<Revision>) {
    if state.starts.facts.is_none() {
        return;
    }
    for pane in panes {
        state.starts.rows.entry(pane).or_insert_with(|| StartRow { need_rev: revision, ..StartRow::new(run, Some(Debt::Seated)) });
    }
}

/// Panes a teardown takes down — closed, archived, suspended — are owed
/// nothing more, and their steps are taken back.
pub fn stopping(state: &mut State, panes: &[PaneId]) {
    for pane in panes {
        let row = state.starts.rows.remove(pane);
        withdraw(state, row);
    }
}

/// A wake asked for already, by the id an ask joining it is told — not one
/// held by a refusal: asking again is asking anew.
pub fn asked(state: &State, pane: PaneId) -> Option<OpId> {
    state.starts.rows.get(&pane).filter(|row| row.debt == Some(Debt::Manual) && row.wait_seq.is_none()).map(StartRow::joined)
}

/// A suspended pane asked for by name: its resume is the attempt.
pub fn resuming(state: &mut State, pane: PaneId, run: RunId) {
    if state.starts.facts.is_some() {
        let row = state.starts.rows.insert(pane, StartRow::new(run, Some(Debt::Manual)));
        withdraw(state, row);
    }
}

/// A resume over: refused, the wake it was is dropped.
pub fn resumed(state: &mut State, run: RunId, refused: bool) {
    if refused {
        state.starts.rows.retain(|_, row| row.run != run);
    }
}

/// A restart accepted: the pane is owed its start back, a new attempt — the
/// one it replaces moves nothing more.
pub fn restarted(state: &mut State, pane: PaneId, by: OpId, mode: RestartMode) {
    if state.starts.facts.is_some() {
        let row = state.starts.rows.insert(pane, StartRow::new(RunId(by), Some(Debt::Restart { by, mode })));
        withdraw(state, row);
    }
}

/// The person asks for a pane that is not suspended by name: it is owed a
/// start by request, and marked asked for when its marker does not say so
/// yet. Taken only with a real id to tell: the step that writes it — the one
/// out already, when there is — or, the marker reading asked for already, the
/// operation the pane's attempt began with. A wake with neither — one that
/// could only wait, or a pane whose attempt this run never saw begin — is
/// refused: no id is handed out that no work stands behind.
pub fn wake(state: &mut State, ask: AskId, pane: PaneId, fx: &mut Fx) {
    let Some(fact) = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)) else {
        return fx.answer(ask, Answer::refused(Refusal::Busy));
    };
    if fact.idle == StartIdle::Ready {
        return fx.answer(ask, Answer::refused(Refusal::NotFound));
    }
    let written = matches!(fact.idle, StartIdle::Waking { origin: WakeOrigin::Manual, .. });
    // A new explicit ask: a refusal it met before no longer holds it. A
    // pane on its way keeps its attempt; a new one is numbered by its first
    // step.
    let next = RunId(OpId(state.next.op.upcoming()));
    let known = state.starts.rows.get(&pane).cloned();
    let attempt = known.as_ref().map(|row| row.run);
    let row = StartRow { debt: Some(Debt::Manual), wait_seq: None, ..known.unwrap_or_else(|| StartRow::new(next, None)) };
    let decision = judge(state, pane, Some(&row));
    let op = match (decision.next, row.step, attempt) {
        (NextStart::SetWake(edit), _, _) => {
            let id = state.mint_op();
            state.starts.rows.insert(pane, row);
            issue(state, pane, id, edit);
            id
        }
        (NextStart::Wait, Some(step), _) => {
            state.starts.rows.insert(pane, row);
            step
        }
        (NextStart::Wait, None, Some(run)) if written => {
            state.starts.rows.insert(pane, row);
            run.0
        }
        (NextStart::Wait, None, _) => {
            let refusal = match decision.cause {
                Cause::SessionsDown => Refusal::SessionsDown,
                Cause::Gone => Refusal::NotFound,
                _ => Refusal::Busy,
            };
            return fx.answer(ask, Answer::refused(refusal));
        }
    };
    fx.answer(ask, Answer::Accepted { op, minted: Minted::default() });
}
