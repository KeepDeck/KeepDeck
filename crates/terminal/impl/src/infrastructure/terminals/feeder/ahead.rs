//! Replies that need not wait behind the program's output: a block packed,
//! a budget wake and a write done. The feeder takes all of them waiting
//! before each message of its inbox, so the reservations they carry come
//! back to the budget without waiting for the output accepted before them.
//! Every other message, a failed write's result too, keeps its place in the
//! inbox: what decides on a failure may depend on what came before it.

use std::mem;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use super::Inbound;
use crate::infrastructure::packer::SpillWriteOutcome;
#[cfg(feature = "bench-window")]
use crate::infrastructure::packer::SpillWriteResult;
use crate::infrastructure::render_loop::lock;

/// One feeder's replies that wait ahead of its inbox, and the inbox, where a
/// nudge wakes the feeder for them.
pub(super) struct Ahead {
    state: Mutex<State>,
    inbox: Sender<Inbound>,
}

struct State {
    replies: Vec<Inbound>,
    /// A nudge waits in the inbox, not yet received: a reply put ahead now
    /// sends none, as the feeder will take it on receiving that one.
    nudged: bool,
    /// The feeder ended: a reply comes too late, and is dropped.
    closed: bool,
}

impl Ahead {
    pub(super) fn new(inbox: Sender<Inbound>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                replies: Vec::new(),
                nudged: false,
                closed: false,
            }),
            inbox,
        })
    }

    /// Hands `message` to the feeder: ahead of its inbox when it is a reply
    /// that may go there, else in the inbox's order. Whether the feeder may
    /// still take it; one it may not is dropped here, its reservation with
    /// it, out of the lock.
    pub(super) fn send(&self, message: Inbound) -> bool {
        if !goes_ahead(&message) {
            return self.inbox.send(message).is_ok();
        }
        let mut state = lock(&self.state);
        if state.closed {
            drop(state);
            drop(message);
            return false;
        }
        state.replies.push(message);
        let nudge = !mem::replace(&mut state.nudged, true);
        drop(state);
        // A feeder already gone is closed soon: what is put ahead now is
        // dropped then.
        if nudge {
            let _ = self.inbox.send(Inbound::Ahead);
        }
        true
    }

    /// Moves every reply waiting now into `into`, empty, in the order they
    /// came. `nudge`: the inbox's nudge was received, and the next reply
    /// sends another.
    pub(super) fn take(&self, into: &mut Vec<Inbound>, nudge: bool) {
        debug_assert!(into.is_empty(), "the replies taken before are handled");
        let mut state = lock(&self.state);
        if nudge {
            state.nudged = false;
        }
        mem::swap(&mut state.replies, into);
    }

    /// Takes the oldest write's answer waiting now out of the replies: the
    /// others keep their order, and the inbox's nudge still stands for them.
    #[cfg(feature = "bench-window")]
    pub(super) fn take_written(&self) -> Option<SpillWriteResult> {
        let mut state = lock(&self.state);
        let written = |reply: &Inbound| matches!(reply, Inbound::SpillWritten(_));
        let at = state.replies.iter().position(written)?;
        match state.replies.remove(at) {
            Inbound::SpillWritten(result) => Some(result),
            _ => unreachable!("a write's answer was just found there"),
        }
    }

    /// The feeder ends: every reply waiting is dropped, out of the lock, and
    /// so is every later one.
    pub(super) fn close(&self) {
        let replies = {
            let mut state = lock(&self.state);
            state.closed = true;
            mem::take(&mut state.replies)
        };
        drop(replies);
    }
}

/// Whether `message` is a reply the feeder takes ahead of its inbox: one
/// that only gives back what was asked for — a packed block, room in the
/// budget, a written record.
fn goes_ahead(message: &Inbound) -> bool {
    match message {
        Inbound::Packed(_) | Inbound::Wake(_) => true,
        Inbound::SpillWritten(result) => matches!(result.outcome, SpillWriteOutcome::Written(_)),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
