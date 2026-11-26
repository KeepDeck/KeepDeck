//! A write refused with a conflict (§6): whether it landed is told by the
//! receipt the store keeps on the board's row, read back. Ours — it
//! landed. Another's — the board is read again and every intent not yet
//! written is decided again on it, in order, with its own time.

use super::intent::{decide, retarget, Refusal};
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Its number in this life of the board.
    pub id: u64,
    /// The revision the withdrawn change had made.
    pub rev: u64,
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
    let confirming = held.flight.as_ref().is_some_and(|flight| flight.phase == Phase::Confirming);
    if confirming && held.reread.is_none() && held.fault.is_none() {
        held.rereads += 1;
        held.reread = Some(Rereading { generation: facts.generation, attempt: held.rereads, why: Why::Conflict });
    }
}

/// The board read again under `generation` by `attempt`. Answers whether
/// it was the read owed.
pub(super) fn reread(held: &mut Held, facts: &Facts, generation: u64, attempt: u32, read: Read, notices: &mut Vec<Notice>, effects: &mut Vec<Effect>) -> bool {
    let Some(owed) = held.reread.take_if(|owed| owed.attempt == attempt && owed.generation == generation) else {
        return false;
    };
    if generation < facts.generation {
        // Read under a file since replaced: it tells of no file the board
        // writes to now. The write it was about goes; the overlay owed to
        // the new file takes over.
        if owed.why == Why::Conflict {
            held.flight = None;
        }
        return true;
    }
    let loaded = match read {
        Read::Board(loaded) => *loaded,
        Read::Nothing => LoadedBoard::empty(),
        Read::Off => return stop(held, owed, NotSaved::Off, effects),
        Read::Unreadable(fault) => return stop(held, owed, NotSaved::Unreadable(fault), effects),
    };
    let confirmed = super::Confirmed { board: loaded.board, store_rev: loaded.store_rev, landings: loaded.landings, receipt: loaded.receipt, generation };
    if owed.why == Why::Overlay {
        // Memory is newer than the file: all the board holds goes over it.
        held.confirmed = confirmed;
        held.overlay = None;
        if held.data != held.confirmed.board {
            held.rev += 1;
        }
        return true;
    }
    let flight = held.flight.take().expect("a write awaiting its receipt");
    if flight.generation < generation {
        // The write went to a file since replaced: the new file's receipt
        // tells nothing of it. What the board holds is intact, and the
        // overlay owed to the new file writes it all.
        return true;
    }
    if confirmed.receipt.as_deref() == Some(flight.id.as_str()) {
        // Ours landed.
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
fn decide_again(held: &mut Held, facts: &Facts, notices: &mut Vec<Notice>, effects: &mut Vec<Effect>) {
    let mut data = held.confirmed.board.clone();
    if let Some(teams) = &facts.teams {
        data.keep_teams(teams);
    }
    let mut kept = Vec::new();
    for unsaved in std::mem::take(&mut held.unsaved) {
        // The task an intent named is the one it named then, by its uid —
        // under whatever key it stands now, or gone.
        let decided = retarget(&data, &unsaved.op, unsaved.target.as_deref())
            .and_then(|op| decide(&data, facts.teams.as_ref(), &op, &unsaved.actor, &unsaved.roster, unsaved.at));
        match decided {
            Ok(decided) => {
                data = decided.board;
                if let Some(waiter) = held.waiting.iter_mut().find(|waiter| waiter.ask == unsaved.ask) {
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
                None => notices.push(Notice { id: notices.len() as u64 + 1, rev: unsaved.rev, refusal }),
            },
        }
    }
    held.data = data;
    held.unsaved = kept;
}

/// The read did not come back whole: its callers hear "not saved", and the
/// board tries again after the pause. A write sent again after a lost
/// outcome may have landed, so it is held and its receipt read again then;
/// a first send's conflict was its answer, and it goes. An overlay stays
/// owed.
fn stop(held: &mut Held, owed: Rereading, code: NotSaved, effects: &mut Vec<Effect>) -> bool {
    let (write, to) = match held.flight.take() {
        Some(flight) if flight.attempt > 0 => {
            let kept = (flight.id.clone(), flight.to);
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
