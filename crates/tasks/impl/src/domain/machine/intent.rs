//! An intent: what a caller asks of the board, decided whole on the board as
//! it stands — all of it, or none (`src/app/tasks/tasksService.ts`).

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::board::Board;
use crate::domain::change::{transition, Context, TaskChange};
use crate::domain::create::{create_task, duplicate_task, NewTask, NotCarried};
use crate::domain::model::{Actor, Task};
use crate::domain::refusal::TaskRefusal;
use crate::domain::transfer::{transfer_task, TransferTeams};

/// One thing a caller asks of the board, as the page and the agents ask it
/// today: changes to one task, applied in order; a task made, copied or
/// handed to another team. The uid a new task takes is drawn by the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Op {
    /// Changes to the task `id`, each on the board the one before it left.
    Change { id: String, changes: Vec<TaskChange> },
    Create { task: NewTask, uid: String },
    Duplicate { id: String, uid: String },
    Transfer { id: String, teams: TransferTeams },
}

/// Why the board did not take what was asked: the rules' refusal, or the
/// board's own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "tasks/")]
pub enum Refusal {
    Task(TaskRefusal),
    Board(BoardRefusal),
}

impl From<TaskRefusal> for Refusal {
    fn from(refusal: TaskRefusal) -> Refusal {
        Refusal::Task(refusal)
    }
}

impl From<BoardRefusal> for Refusal {
    fn from(refusal: BoardRefusal) -> Refusal {
        Refusal::Board(refusal)
    }
}

/// The board's own refusals: what it does not hold, and the states in which
/// it takes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum BoardRefusal {
    UnknownTask { id: String },
    /// A transfer to a team the board does not know to be live.
    UnknownTeam { team: String },
    /// Nothing can be written to the store now, and why.
    ReadOnly { condition: Condition },
    /// The board does not hold together as read.
    Unreadable { fault: LoadFault },
    /// The board is still being read.
    Loading,
    /// The boards are being turned off.
    Off,
    /// The pane, its team or its workspace is closing.
    Closing,
    /// The workspace was forgotten: its board is gone, or going.
    Forgotten,
    /// This life of the board has ended; a fresh one may take the ask.
    Closed,
}

/// Why the store takes no write now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum Condition {
    Damaged,
    Missing,
    TooNew,
    /// A recovered file whose boards are still being moved in.
    Pending,
    /// The boards' move into a recovered file failed.
    Failed,
}

/// Why a board could not be read whole. The world's words travel as data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum LoadFault {
    /// Its rows do not hold together as one board.
    Inconsistent { detail: String },
    /// The store could not read it.
    Failed { detail: String },
}

/// An intent decided: the board it leaves, the tasks it touched as they now
/// stand, and what a copy left at its default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Decided {
    pub board: Board,
    pub tasks: Vec<Arc<Task>>,
    pub not_carried: Vec<NotCarried>,
}

/// The task `op` names, by its uid on `board`: what deciding it again
/// follows, whatever key it stands under then. A task being made has none.
pub(super) fn target(board: &Board, op: &Op) -> Option<String> {
    match op {
        Op::Change { id, .. } | Op::Duplicate { id, .. } | Op::Transfer { id, .. } => board.find(id).map(|task| task.uid.clone()),
        Op::Create { .. } => None,
    }
}

/// `op` naming the task `target` (a uid) as `board` keys it now — or, the
/// task gone from it, refused by the key it was asked by.
pub(super) fn retarget(board: &Board, op: &Op, target: Option<&str>) -> Result<Op, Refusal> {
    let Some(uid) = target else { return Ok(op.clone()) };
    let Some(task) = board.by_uid(uid) else {
        let id = match op {
            Op::Change { id, .. } | Op::Duplicate { id, .. } | Op::Transfer { id, .. } => id.clone(),
            Op::Create { .. } => String::new(),
        };
        return Err(BoardRefusal::UnknownTask { id }.into());
    };
    let id = task.id.clone();
    Ok(match op {
        Op::Change { changes, .. } => Op::Change { id, changes: changes.clone() },
        Op::Duplicate { uid, .. } => Op::Duplicate { id, uid: uid.clone() },
        Op::Transfer { teams, .. } => Op::Transfer { id, teams: teams.clone() },
        Op::Create { .. } => op.clone(),
    })
}

/// `op` decided on `board` as `actor` asks, at `at`, the task's team's role
/// addresses being `roster` and the workspace's live teams `teams` — or why
/// not. A batch of changes is decided on a copy, each change on the board
/// the one before it left, and the board is taken only when every one passed.
pub(super) fn decide(board: &Board, teams: Option<&BTreeSet<String>>, op: &Op, actor: &Actor, roster: &[String], at: i64) -> Result<Decided, Refusal> {
    let ctx = Context { roster, at };
    let mut next = board.clone();
    let found = |id: &str| board.find(id).cloned().ok_or_else(|| Refusal::from(BoardRefusal::UnknownTask { id: id.into() }));
    match op {
        Op::Change { id, changes } => {
            let mut task = found(id)?;
            for change in changes {
                task = transition(&mut next, &task, change, actor, ctx)?;
            }
            Ok(Decided { board: next, tasks: vec![task], not_carried: Vec::new() })
        }
        Op::Create { task, uid } => {
            let made = create_task(&mut next, task, actor, ctx, uid)?;
            Ok(Decided { board: next, tasks: vec![made], not_carried: Vec::new() })
        }
        Op::Duplicate { id, uid } => {
            let source = found(id)?;
            let copied = duplicate_task(&mut next, &source, actor, ctx, uid)?;
            Ok(Decided { board: next, tasks: vec![copied.copy, copied.source], not_carried: copied.not_carried })
        }
        Op::Transfer { id, teams: names } => {
            let task = found(id)?;
            if !teams.is_some_and(|live| live.contains(&names.to.id)) {
                return Err(BoardRefusal::UnknownTeam { team: names.to.id.clone() }.into());
            }
            let moved = transfer_task(&mut next, &task, names, actor, at)?;
            Ok(Decided { board: next, tasks: vec![moved], not_carried: Vec::new() })
        }
    }
}
