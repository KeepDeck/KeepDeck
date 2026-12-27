//! What TS sees of the machine: one snapshot of its state — the phases, the
//! actions each team allows, «forgotten», the commands owed to the owners and
//! which operations are over.
//! There is no second channel: a command is in the snapshot until its owner
//! answers, a deck command until it is durable or rejected.

use super::boot::Boot;
use super::start::StartProjection;
use super::{capture, Forgotten, Kind, State, TearPhase};
use crate::domain::command::{Cmd, Owner};
use crate::domain::ids::{CommandId, OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::model::{Refusal, Teardown};
use crate::domain::world::TeamAt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    /// Where a team stands by its folder alone, no Close counted: still
    /// being made, failed to be, or standing. Unplaced reads as standing,
    /// though no door meets it: boot keeps the barrier up until it has said
    /// what became of every such team.
    pub fn of_folder(at: &TeamAt) -> TeamPhase {
        match at {
            TeamAt::Creating { .. } => TeamPhase::Creating,
            TeamAt::Failed { .. } => TeamPhase::Failed,
            TeamAt::Attached { .. } | TeamAt::Unplaced => TeamPhase::Live,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct Snapshot {
    /// The barrier is down.
    pub open: bool,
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

/// Where a workspace stands. The snapshot shows it, and every door that
/// makes, lands or launches something reads it: one reading, so what the
/// page is shown and what it is told cannot disagree.
pub fn workspace_phase(state: &State, id: &WorkspaceId) -> Option<WorkspacePhase> {
    let ws = state.world.workspaces.get(id)?;
    Some(if capture::workspace_leaving(state, id) {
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
/// its folder is. Read as [`workspace_phase`] is.
pub fn team_phase(state: &State, id: &TeamId) -> Option<TeamPhase> {
    let team = state.world.teams.get(id)?;
    let closing = state.ops.values().find(|op| op.closing() && (op.scope().teams.contains(id) || op.scope().workspace.as_ref() == Some(&team.workspace)));
    Some(match closing.and_then(|op| op.teardown().map(|t| (op.owed, t.phase))) {
        Some((true, _)) => TeamPhase::Owed,
        Some((false, TearPhase::Reading | TearPhase::Cleaning)) => TeamPhase::TearingDown,
        Some(_) => TeamPhase::Leaving,
        None if state.forgotten.teams.contains(id) => TeamPhase::Leaving,
        None => TeamPhase::of_folder(&team.at),
    })
}

/// Where a pane stands: forgotten, it is leaving; else what a teardown is
/// doing to it, or its rest. Read as [`workspace_phase`] is.
pub fn pane_phase(state: &State, id: &PaneId) -> Option<PanePhase> {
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

pub fn snapshot(state: &State) -> Snapshot {
    let workspaces = state.world.workspaces.keys().filter_map(|id| Some((id.clone(), workspace_phase(state, id)?))).collect();
    let mut teams = BTreeMap::new();
    let mut gates = BTreeMap::new();
    for (id, team) in &state.world.teams {
        // The barrier first, as every intent meets it.
        let gate = |refusal: Option<Refusal>| if state.open() { refusal } else { Some(Refusal::BarrierUp) };
        gates.insert(
            id.clone(),
            TeamGates {
                add_member: gate(capture::landing_blocked(state, &team.workspace, id)),
                close: gate(capture::disband_blocked(state, &team.workspace, id)),
                retry: gate(capture::retry_blocked(state, &team.workspace, id)),
            },
        );
        if let Some(phase) = team_phase(state, id) {
            teams.insert(id.clone(), phase);
        }
    }
    let panes = state.world.panes.keys().filter_map(|&id| Some((id, pane_phase(state, &id)?))).collect();
    let saved = state.saved;
    let mut commands = Vec::new();
    for (&op_id, op) in &state.ops {
        for (index, sent) in op.sent.iter().enumerate() {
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
                continue;
            }
            if matches!(op.kind, Kind::Fork(_)) && matches!(sent.cmd, Cmd::Release { .. }) && !super::rows::saved(op, saved) {
                continue;
            }
            if sent.cmd.forgets() && !state.boot.cleans() {
                continue;
            }
            if !sent.settled(saved) && !matches!(sent.outcome, Some(crate::domain::command::Outcome::Rejected { .. })) {
                let id = CommandId { op: op_id, index: index as u32 };
                commands.push(Due { id, owner: sent.cmd.owner(), cmd: sent.cmd.clone() });
            }
        }
    }
    Snapshot {
        open: state.open(),
        sessions_down: state.sessions_down,
        forgotten: state.forgotten.clone(),
        workspaces,
        teams,
        gates,
        panes,
        commands,
        operations: operations(state),
        starts: super::start::projection(state),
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
