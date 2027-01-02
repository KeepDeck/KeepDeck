//! What TS sees of the machine: one snapshot of its state — the phases, the
//! actions each team allows, «forgotten», the commands owed to the owners and
//! which operations are over.
//! There is no second channel: a command is in the snapshot until its owner
//! answers, a deck command until it is durable or rejected.

use super::boot::Boot;
use super::start::StartProjection;
use super::{capture, Forgotten, Kind, Op, State, TearPhase};
use crate::domain::command::{Cmd, Owner};
use crate::domain::dir::Dir;
use crate::domain::ids::{CommandId, OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::model::{Refusal, Teardown};
use crate::domain::world::TeamAt;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum WorkspacePhase {
    Live,
    Closing,
    Archiving,
    Archived,
    Restoring,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum TeamPhase {
    Creating,
    Failed,
    Live,
    /// A Close has it: its sessions are being stopped.
    Leaving,
    /// Its folders are being removed.
    TearingDown,
    /// A cleanup step failed; the next launch retries it.
    Owed,
}

impl TeamPhase {
    /// Where a team stands by its folder alone, before journal holds.
    pub fn of_folder(at: &TeamAt) -> TeamPhase {
        match at {
            TeamAt::Creating { .. } => TeamPhase::Creating,
            TeamAt::Failed { .. } => TeamPhase::Failed,
            TeamAt::Attached { .. } => TeamPhase::Live,
            TeamAt::Unplaced { .. } => TeamPhase::Owed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum PanePhase {
    Live,
    Leaving,
    Restarting,
    Stopping,
    Suspending,
    Suspended,
}

/// What a team allows now: for each of its actions, the refusal its intent
/// would meet — none when it would go. The intents' own rules, so an offer
/// and its answer cannot disagree; TS only words them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct TeamGates {
    pub add_member: Option<Refusal>,
    pub close: Option<Refusal>,
    pub retry: Option<Refusal>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct CloseFailure {
    pub workspace: WorkspaceId,
    pub name: Option<String>,
    pub op: OpId,
    pub attempt: u32,
    pub can_resolve: bool,
    pub failures: Vec<crate::domain::journal::CloseGitFailure>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct Snapshot {
    /// Only this page may carry the page-owned commands.
    #[serde(default)]
    #[ts(type = "number")]
    pub page: u64,
    /// The barrier is down.
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub migration: Option<super::migration::DeckMigration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub missing_bindings: Option<Vec<super::migration::MissingBinding>>,
    /// These operations outlive the workspace rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub close_failures: Option<Vec<CloseFailure>>,
    pub sessions_down: bool,
    pub forgotten: Forgotten,
    pub workspaces: BTreeMap<WorkspaceId, WorkspacePhase>,
    pub teams: BTreeMap<TeamId, TeamPhase>,
    pub gates: BTreeMap<TeamId, TeamGates>,
    pub panes: BTreeMap<PaneId, PanePhase>,
    /// Commands owed to owners, in order.
    pub commands: Vec<Due>,
    /// Which operations of this launch are over. A snapshot of an older
    /// build, without it, says no operation is.
    #[serde(default)]
    pub operations: Operations,
    /// How its panes are brought up: none while the page brings them up
    /// itself, and from a build before it.
    #[serde(default)]
    pub starts: Option<StartProjection>,
}

/// The operations of this launch: each one it begins is numbered below
/// `begun_below` from then on, as is each its boot restored from the journal
/// (`Answer::Booted`'s `finishing`), and is in `open` until it is over — its
/// work, and the removal of its entry from the journal, done. Such an
/// operation below the bound and not open is over, whatever its answer was:
/// that it ended says nothing of how. Before the boot, every entry on the
/// journal is open. A number below the bound that names none of them — an
/// earlier launch's, or an entry the boot did not restore — says nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct Operations {
    pub begun_below: OpId,
    pub open: Vec<OpId>,
}

impl Default for Operations {
    /// None begun: no operation is said to be over.
    fn default() -> Operations {
        Operations { begun_below: OpId(0), open: Vec::new() }
    }
}

/// A command due to its owner, the owner named — so TS routes by it and
/// keeps no copy of which owner carries out which command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Due {
    pub id: CommandId,
    pub owner: Owner,
    pub cmd: Cmd,
}

/// A snapshot with the version of the state it was read from — TS keeps the
/// higher one, within one machine's life.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Versioned {
    #[ts(type = "number")]
    pub version: u64,
    pub snapshot: Snapshot,
}

/// What the page hears on its one channel: each snapshot of the machine it
/// listens to, and last — once — that this machine stopped. A stopped
/// machine is not started again: nothing starts or closes until KeepDeck
/// restarts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Heard {
    Snapshot { versioned: Box<Versioned> },
    Stopped,
}

struct ScopedOp<'a> {
    id: OpId,
    op: &'a Op,
    scope: capture::Scope,
}

// Index the first closing operation in the same order as the live scan.
// A workspace close and a team close can both cover the same team.
#[derive(Default)]
struct Batch<'a> {
    rows: Vec<ScopedOp<'a>>,
    leaving: BTreeSet<Dir>,
    workspace: BTreeMap<WorkspaceId, usize>,
    team: BTreeMap<TeamId, usize>,
}

/// A read cannot outlive the state it describes. A single intent reads on
/// demand. A batch builds the scopes once and the snapshot also shares its
/// output phase maps with every decision made while rendering it.
pub(super) struct Reading<'a> {
    pub state: &'a State,
    scopes: Option<Box<Batch<'a>>>,
    workspaces: BTreeMap<WorkspaceId, WorkspacePhase>,
    teams: BTreeMap<TeamId, TeamPhase>,
    panes: BTreeMap<PaneId, PanePhase>,
}

impl<'a> Reading<'a> {
    pub fn live(state: &'a State) -> Self {
        Self { state, scopes: None, workspaces: BTreeMap::new(), teams: BTreeMap::new(), panes: BTreeMap::new() }
    }

    pub fn batch(state: &'a State) -> Self {
        if state.ops.is_empty() {
            return Self::live(state);
        }
        let mut batch = Box::<Batch>::default();
        for (&id, op) in &state.ops {
            let scope = op.scope();
            let index = batch.rows.len();
            if op.closing() {
                if let Some(workspace) = &scope.workspace {
                    batch.workspace.entry(workspace.clone()).or_insert(index);
                }
                for team in &scope.teams {
                    batch.team.entry(team.clone()).or_insert(index);
                }
            }
            batch.leaving.extend(scope.leaving.iter().cloned());
            batch.rows.push(ScopedOp { id, op, scope });
        }
        Self { scopes: Some(batch), ..Self::live(state) }
    }

    pub fn holders(&self, includes: impl Fn(&capture::Scope) -> bool) -> Vec<OpId> {
        match &self.scopes {
            Some(ops) => ops.rows.iter().filter(|row| includes(&row.scope)).map(|row| row.id).collect(),
            None => self.state.ops.iter().filter(|(_, op)| includes(&op.scope())).map(|(&id, _)| id).collect(),
        }
    }

    pub fn closing(&self, workspace: &WorkspaceId, team: Option<&TeamId>) -> Option<&Op> {
        match &self.scopes {
            Some(batch) => {
                let whole = batch.workspace.get(workspace);
                let one = team.and_then(|id| batch.team.get(id));
                let first = whole.into_iter().chain(one).min()?;
                Some(batch.rows[*first].op)
            }
            None => self.state.ops.values().filter(|op| op.closing()).find(|op| {
                let scope = op.scope();
                scope.workspace.as_ref() == Some(workspace) || team.is_some_and(|id| scope.teams.contains(id))
            }),
        }
    }

    pub fn folder_leaving(&self, dir: &Dir) -> bool {
        match &self.scopes {
            Some(batch) => batch.leaving.contains(dir),
            None => self.state.ops.values().any(|op| op.scope().leaving.contains(dir)),
        }
    }

    /// Where a workspace stands. The snapshot shows it, and every door that
    /// makes, lands or launches something reads it: one reading, so what the
    /// page is shown and what it is told cannot disagree.
    pub(super) fn workspace_phase(&self, id: &WorkspaceId) -> Option<WorkspacePhase> {
        if let Some(phase) = self.workspaces.get(id) {
            return Some(*phase);
        }
        let state = self.state;
        let ws = state.world.workspaces.get(id)?;
        Some(if self.workspace_leaving(id) {
            WorkspacePhase::Closing
        } else if capture::archiving(state, id) {
            WorkspacePhase::Archiving
        } else if state.ops.values().any(|op| &op.workspace == id && matches!(op.kind, Kind::Restore)) {
            WorkspacePhase::Restoring
        } else if ws.archived {
            WorkspacePhase::Archived
        } else {
            WorkspacePhase::Live
        })
    }

    /// Where a team stands: what a Close of it, or of its workspace, is doing;
    /// forgotten — a fork's team being taken back — it is leaving; else where
    /// its folder is. Read as [`Self::workspace_phase`] is.
    pub(super) fn team_phase(&self, id: &TeamId) -> Option<TeamPhase> {
        if let Some(phase) = self.teams.get(id) {
            return Some(*phase);
        }
        let state = self.state;
        let team = state.world.teams.get(id)?;
        let closing = self.closing(&team.workspace, Some(id));
        Some(match closing.and_then(|op| op.teardown().map(|t| (op.owed, t.phase))) {
            Some((true, _)) => TeamPhase::Owed,
            Some((false, TearPhase::Reading | TearPhase::Cleaning)) => TeamPhase::TearingDown,
            Some(_) => TeamPhase::Leaving,
            None if state.forgotten.teams.contains(id) => TeamPhase::Leaving,
            None if state.ops.values().any(|op| super::create::team_made_by(op).is_some_and(|create| &create.team == id && (op.owed || create.uncertain()))) => TeamPhase::Owed,
            None => TeamPhase::of_folder(&team.at),
        })
    }

    /// Where a pane stands: forgotten, it is leaving; else what a teardown is
    /// doing to it, or its rest. Read as [`Self::workspace_phase`] is.
    pub(super) fn pane_phase(&self, id: &PaneId) -> Option<PanePhase> {
        if let Some(phase) = self.panes.get(id) {
            return Some(*phase);
        }
        let state = self.state;
        let pane = state.world.panes.get(id)?;
        if state.forgotten.pane(&state.world, id) {
            return Some(PanePhase::Leaving);
        }
        let holder = state.ops.values().find_map(|op| op.teardown().filter(|t| t.panes.contains(id)).map(|t| t.kind));
        Some(match holder {
            Some(Teardown::Restart) => PanePhase::Restarting,
            Some(Teardown::Stop) => PanePhase::Stopping,
            Some(Teardown::Suspend) => PanePhase::Suspending,
            Some(Teardown::Archive) | None if pane.suspended => PanePhase::Suspended,
            Some(Teardown::Archive) | None => PanePhase::Live,
            Some(_) => PanePhase::Leaving,
        })
    }
}

/// Borrow only the commands that may be delivered now. Native owners and
/// the page observe the same barriers even when no page snapshot is built.
pub fn due_commands(state: &State) -> impl Iterator<Item = (CommandId, &Cmd)> {
    let saved = state.saved;
    state.ops.iter().flat_map(move |(&op_id, op)| {
        op.sent.iter().enumerate().filter_map(move |(index, sent)| {
            // A forgetting restored from the journal into a launch whose deck
            // did not load for work stays owed: kept, under its id, and not
            // handed to its owner until a launch that reads the deck whole.
            // Older journals can contain cleanup alongside a still unpaid
            // row write. Replaying a command must respect the same barrier.
            if op.teardown().is_some_and(|t| t.restored && t.phase != TearPhase::Abandoned && match sent.cmd {
                Cmd::SettleArchive { .. } => t.phase != TearPhase::Cleaning,
                Cmd::Release { .. } | Cmd::ReleasePlugins { .. } => matches!(t.phase, TearPhase::Retiring | TearPhase::Stopping),
                _ => sent.cmd.forgets() && t.phase != TearPhase::Cleaning,
            }) {
                return None;
            }
            if matches!(op.kind, Kind::Fork(_)) && matches!(sent.cmd, Cmd::Release { .. }) && !super::rows::saved(op, saved) {
                return None;
            }
            if sent.cmd.forgets() && !state.boot.cleans() {
                return None;
            }
            if !sent.settled(saved) && !matches!(sent.outcome, Some(crate::domain::command::Outcome::Rejected { .. })) {
                Some((CommandId { op: op_id, index: index as u32 }, &sent.cmd))
            } else {
                None
            }
        })
    })
}

pub fn snapshot(state: &State) -> Snapshot {
    let mut read = Reading::batch(state);
    read.workspaces = state.world.workspaces.keys().filter_map(|id| Some((id.clone(), read.workspace_phase(id)?))).collect();
    read.teams = state.world.teams.keys().filter_map(|id| Some((id.clone(), read.team_phase(id)?))).collect();
    read.panes = state.world.panes.keys().filter_map(|&id| Some((id, read.pane_phase(&id)?))).collect();
    let mut gates = BTreeMap::new();
    for (id, team) in &state.world.teams {
        // The barrier first, as every intent meets it.
        let gate = |refusal: Option<Refusal>| if state.open() { refusal } else { Some(Refusal::BarrierUp) };
        gates.insert(
            id.clone(),
            TeamGates {
                add_member: gate(capture::landing_blocked(&read, &team.workspace, id)),
                close: gate(capture::disband_blocked_in(&read, &team.workspace, id)),
                retry: gate(capture::retry_blocked(&read, &team.workspace, id)),
            },
        );
    }
    let starts = super::start::projection(&read);
    let Reading { workspaces, teams, panes, .. } = read;
    let commands = due_commands(state).map(|(id, cmd)| Due { id, owner: cmd.owner(), cmd: cmd.clone() }).collect();
    let failures: Vec<_> = state.ops.iter().filter_map(|(&id, op)| super::teardown::close_failure(state, id, op)).collect();
    Snapshot {
        page: state.page,
        close_failures: (!failures.is_empty()).then_some(failures),
        open: state.open(),
        migration: state.migration.as_ref().map(|pending| pending.plan.clone()),
        missing_bindings: (state.open() && !state.usage.missing_bindings.is_empty()).then(|| state.usage.missing_bindings.clone()),
        sessions_down: state.sessions_down,
        forgotten: state.forgotten.clone(),
        workspaces,
        teams,
        gates,
        panes,
        commands,
        operations: operations(state),
        starts,
    }
}

/// The operations of this launch, as `Operations` says them: before the
/// boot, the journal's entries are not restored yet, and are open.
fn operations(state: &State) -> Operations {
    let mut open: Vec<OpId> = state.ops.keys().copied().collect();
    if let Boot::Waiting { journal } = &state.boot {
        open.extend(journal.iter().map(|entry| entry.op));
        open.sort();
        open.dedup();
    }
    Operations { begun_below: OpId(state.next.op.upcoming()), open }
}
