//! A write refused with a conflict (§6): whether it landed is told by the
//! receipt the store keeps on the board's row, read back. Ours — it
//! landed. Another's — the board is read again and every intent not yet
//! written is decided again on it, in order, with its own time.

use serde::Serialize;
use ts_rs::TS;

use crate::domain::log::LogAuthor;

use super::intent::{decide, rebind, AskedAct, Refusal};
use super::write::{Fault, NotSaved, Phase};
use super::{Answer, Effect, Facts, Held, LoadedBoard, Read};

/// Conflict rounds in a row — a conflict, the receipt another's, the
/// intents decided again — after which the next write waits for the pause.
/// The brake comes after the receipt: a write is never let go unread.
pub const ROUNDS_MAX: u32 = 3;

/// Why the board is read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// A write was refused with a conflict: the receipt tells whose landed.
    Conflict,
    /// The store's file was replaced: what the board holds is written over
    /// the new file's board, whatever it held written under the old one.
    Overlay,
}

/// A read of the board owed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rereading {
    pub generation: u64,
    pub attempt: u32,
    pub why: Why,
}

/// What became of an intent decided again that no longer passes, once its
/// caller had already heard it was taken: its change is withdrawn, and the
/// board says so.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Notice {
    /// Its number in this life of the board.
    #[ts(type = "number")]
    pub id: u64,
    /// The revision the withdrawn change had made.
    #[ts(type = "number")]
    pub rev: u64,
    /// The keys of the tasks its caller heard it touched: what the change
    /// withdrawn was about.
    pub tasks: Vec<String>,
    /// Who asked for it, and for what.
    pub by: LogAuthor,
    pub asked: AskedAct,
    pub refusal: Refusal,
}

/// The write in flight was refused with a conflict: it is held while the
/// board is read again to learn whether it landed.
pub(super) fn conflict(held: &mut Held) {
    if let Some(flight) = held.flight.as_mut() {
        flight.phase = Phase::Confirming;
    }
}

/// Asks for the read a write awaiting its receipt needs, unless a refusal
/// waits for its pause first.
pub(super) fn confirm(held: &mut Held, facts: &Facts) {
    if let Some(flight) = held.flight.as_mut().filter(|f| f.phase == Phase::WaitingForTeams) {
        let Some(live) = &facts.teams else { return };
        let targets = flight.change.tasks.iter().filter_map(|row| row.task.team_id.as_ref());
        if targets.chain(&flight.writers).any(|team| !live.contains(team)) {
            flight.phase = Phase::Confirming;
        }
    }
    let confirming = held.flight.as_ref().is_some_and(|flight| flight.phase == Phase::Confirming);
    if confirming && facts.teams.is_some() && facts.leaving.is_empty() && held.reread.is_none() && held.fault.is_none() {
        held.rereads += 1;
        held.reread = Some(Rereading { generation: facts.generation, attempt: held.rereads, why: Why::Conflict });
    }
}

/// The board read again under `generation` by `attempt`. Answers whether
/// it was the read owed.
pub(super) fn reread(held: &mut Held, facts: &Facts, generation: u64, attempt: u32, read: Read, notices: &mut Vec<Notice>, effects: &mut Vec<Effect>) -> bool {
    // A read owed is of the generation the board knows: one owed under a
    // file since replaced went with it (`write::drop_stale`).
    let Some(owed) = held.reread.take_if(|owed| owed.attempt == attempt && owed.generation == generation) else {
        return false;
    };
    if owed.why == Why::Conflict && (facts.teams.is_none() || !facts.leaving.is_empty()) {
        // A closing transition started during the read. Keep the receipt request
        // pending until a confirmed roster can be used to replay the batch.
        return true;
    }
    let loaded = match read {
        Read::Board(loaded) => *loaded,
        Read::Nothing => LoadedBoard::empty(),
        Read::Unreadable(fault) => return stop(held, owed, NotSaved::Unreadable(fault), effects),
        // Refused for a file since replaced, now learned: nothing was read,
        // and what it was read for goes with the old file (`drop_stale`).
        Read::Stale { .. } => return true,
    };
    let confirmed =
        super::Confirmed { board: loaded.board, id: loaded.id, store_rev: loaded.store_rev, landings: loaded.landings, receipt: loaded.receipt };
    if owed.why == Why::Overlay {
        // Memory is newer than the file: all the board holds goes over it.
        if held.overlay_base.is_none() && held.data != confirmed.board {
            held.overlay_base = Some(held.confirmed.board.clone());
        }
        held.confirmed = confirmed;
        held.overlay = None;
        if held.data != held.confirmed.board {
            held.rev += 1;
        }
        return true;
    }
    let flight = held.flight.take().expect("a write awaiting its receipt");
    if confirmed.receipt.as_deref() == Some(flight.id.as_str()) {
        // Ours landed.
        held.overlay_base = None;
        held.confirmed = confirmed;
        held.saved = flight.to;
        held.unsaved.retain(|unsaved| unsaved.rev > flight.to);
        held.rounds = 0;
        held.unknowns = 0;
        super::write::answer(held, None, effects);
        return true;
    }
    held.confirmed = confirmed;
    held.rounds += 1;
    decide_again(held, facts, notices, effects);
    if held.rounds >= ROUNDS_MAX {
        // The brake: what is decided again is held, its callers hear "not
        // saved", and the next write waits for the pause.
        let rev = held.rev;
        super::write::tell_not_saved(held, rev, &NotSaved::Conflict, effects);
        held.fault = Some(Fault { write: flight.id, generation, code: NotSaved::Conflict });
    }
    true
}

/// Every intent not yet written decided again, in order, with its own time
/// and uid, on the board as the store holds it, brought to the live teams.
/// One that passes goes in the next write; one that no longer passes is
/// refused to its caller — or, when its caller already heard it was taken,
/// withdrawn, and the board says so.
pub(super) fn decide_again(held: &mut Held, facts: &Facts, notices: &mut Vec<Notice>, effects: &mut Vec<Effect>) {
    let mut data = held.overlay_base.as_ref().unwrap_or(&held.confirmed.board).clone();
    if let Some(teams) = &facts.teams {
        data.reconcile_assignments(teams, facts.observed_at);
    }
    let mut kept = Vec::new();
    for mut unsaved in std::mem::take(&mut held.unsaved) {
        // The tasks an intent named are the ones it named then, by their
        // uids — under whatever keys they stand now, or gone.
        let decided = rebind(&data, &unsaved.op, &unsaved.binding).and_then(|op| {
            if let (Some(guard), Some(id)) = (&unsaved.guard, op.target()) {
                guard.check_task(&data, id)?;
            }
            if unsaved.op.assignment_target().is_some()
                && (op.assignment_target() != unsaved.op.assignment_target() || unsaved.board_id != held.confirmed.id)
            {
                return Err(super::BoardRefusal::Loading.into());
            }
            decide(&data, facts.teams.as_ref(), &op, &unsaved.actor, &unsaved.roster, unsaved.at)
        });
        match decided {
            Ok(decided) => {
                data = decided.board;
                // Its caller still waiting hears the tasks as they stand now;
                // one answered already heard them as they stood then.
                if let Some(waiter) = held.waiting.iter_mut().find(|waiter| waiter.ask == unsaved.ask) {
                    unsaved.heard = decided.tasks.iter().map(|touched| touched.task.id.clone()).collect();
                    waiter.tasks = decided.tasks;
                    waiter.not_carried = decided.not_carried;
                }
                kept.push(unsaved);
            }
            Err(refusal) => match held.waiting.iter().position(|waiter| waiter.ask == unsaved.ask) {
                Some(at) => {
                    let waiter = held.waiting.remove(at);
                    effects.push(Effect::Reply { ask: waiter.ask, answer: Answer::Refused { refusal } });
                }
                None => notices.push(Notice { id: notices.len() as u64 + 1, rev: unsaved.rev, tasks: unsaved.heard, by: LogAuthor::of(unsaved.actor.name(), unsaved.actor.team()), asked: AskedAct::of(&unsaved.op), refusal }),
            },
        }
    }
    held.data = data;
    held.unsaved = kept;
}

/// The read did not come back whole: its callers hear "not saved", and the
/// board tries again after the pause. A write sent again after a lost
/// outcome may have landed, so it is held and its receipt read again then —
/// and every caller behind it waits on that receipt, so all of them hear;
/// a first send's conflict was its answer, and it goes. An overlay stays
/// owed.
fn stop(held: &mut Held, owed: Rereading, code: NotSaved, effects: &mut Vec<Effect>) -> bool {
    let (write, to) = match held.flight.take() {
        Some(flight) if flight.attempt > 0 => {
            let kept = (flight.id.clone(), held.rev);
            held.flight = Some(flight);
            kept
        }
        Some(flight) => (flight.id, flight.to),
        None => (format!("reread/{}", owed.attempt), held.rev),
    };
    super::write::tell_not_saved(held, to, &code, effects);
    held.fault = Some(Fault { write, generation: owed.generation, code });
    true
}
