//! Deck receipts shared by teardown and fork rollback. A refusal answers
//! the individual delivery, but cannot authorize releasing data.

use super::{Effect, Event, ForkStage, Kind, Op, State, TearPhase, Timer};
use crate::domain::command::{Cmd, Revision};
use crate::domain::ids::{CommandId, OpId};
use keepdeck_fsm::Owed;

/// Only these commands require an affirmative deck receipt. AssignSeat
/// and a failed wake's put-back have their own refusal paths.
pub(super) fn row_write(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::RemovePane { .. } | Cmd::RemoveTeam { .. } | Cmd::RemoveWorkspace { .. }
        | Cmd::MarkArchived { .. } | Cmd::MarkStopped { .. } | Cmd::MarkSuspended { put_back: false, .. } | Cmd::SettleArchive { .. })
}

/// A refused write stays a debt until its replacement succeeds. Earlier
/// answers keep their command ids, so a late reply cannot stand in for it.
fn refused_write(op: &Op, settlement: bool) -> Option<usize> {
    op.sent.iter().enumerate().find_map(|(index, sent)| {
        (row_write(&sent.cmd)
            && matches!(sent.cmd, Cmd::SettleArchive { .. }) == settlement
            && !sent.lapsed
            && sent.rejected().is_some()
            && !op.sent[index + 1..].iter().any(|later| later.cmd == sent.cmd))
            .then_some(index)
    })
}

pub(super) fn saved(op: &Op, saved: Option<Revision>) -> bool {
    refused_write(op, false).is_none()
        && op.sent.iter().filter(|sent| row_write(&sent.cmd) && !matches!(sent.cmd, Cmd::SettleArchive { .. })).all(|sent| sent.settled(saved))
}

pub(super) fn settlement_refused(op: &Op) -> bool {
    refused_write(op, true).is_some()
}

// A command id is also the key of the page's cached answer. A retry takes
// a new slot. Leave the capture in place after persistent failure. Boot
// restores journaled closures with a fresh budget and the same targets.
const RETRY_SECONDS: [u64; 3] = [1, 4, 16];

fn retryable(op: &Op) -> Option<(usize, u64)> {
    if op.owed {
        return None;
    }
    let settlement = match &op.kind {
        Kind::Teardown(t) if t.phase == TearPhase::Stopping => false,
        Kind::Teardown(t) if t.phase == TearPhase::Cleaning => true,
        Kind::Fork(fork) if fork.stage == ForkStage::Undoing => false,
        _ => return None,
    };
    let index = refused_write(op, settlement)?;
    let delay = *RETRY_SECONDS.get(op.sent[index].retries)?;
    Some((index, delay))
}

pub(super) fn retry(state: &mut State, command: CommandId) {
    let Some(op) = state.ops.get_mut(&command.op) else { return };
    let Some((index, _)) = retryable(op) else { return };
    if index == command.index as usize {
        let next = op.send(op.sent[index].cmd.clone());
        op.sent[next].retries = op.sent[index].retries + 1;
    }
}

pub(super) fn work(id: OpId, op: &Op, mut owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    if let Some((index, seconds)) = retryable(op) {
        let command = CommandId { op: id, index: index as u32 };
        owed = owed.after(std::time::Duration::from_secs(seconds), Event::Timer(Timer::RetryDeck { command }));
    }
    owed
}
