//! Writing the board (§5, §6): a write is frozen when there is something to
//! write and none is in flight, carries the change from the confirmed board
//! to the board held, and is sent again, under its id and with its bytes,
//! until its outcome is known.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Serialize;
use ts_rs::TS;

use crate::domain::board::Board;
use crate::domain::diff::{board_diff, BoardDiff, HistoryRewritten};

use super::{Answer, Condition, Effect, Facts, Held, Landing, LoadFault, Waiter};

/// Whether what a board holds is saved, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Saving {
    Saved,
    /// Something asked of it is not written yet: the last write refused,
    /// and why, if it was; the reason this board's store takes no write now,
    /// as its machine knows it; and whether the board goes on trying on its
    /// own — not after a refusal no retry can help.
    Owed { fault: Option<NotSaved>, store: Option<Condition>, retrying: bool },
}

impl Saving {
    /// How `held` stands with the store its `facts` describe: owed while it
    /// owes what was asked of it.
    pub fn of(held: &Held, facts: &Facts) -> Saving {
        if !held.owes() {
            return Saving::Saved;
        }
        Saving::Owed {
            fault: held.fault.as_ref().map(|fault| fault.code.clone()),
            store: facts.store.read_only(),
            retrying: held.fault.as_ref().is_none_or(Fault::retries),
        }
    }
}

/// The pause before a write whose outcome is unknown is sent again.
pub const RESEND_AFTER: Duration = Duration::from_secs(1);
/// The pause before a write the store refused is tried again.
pub const RETRY_AFTER: Duration = Duration::from_secs(3);
/// Unknown outcomes in a row after which the write is stuck (`stuck`): every
/// caller behind it hears "not saved" — those waiting and those still to
/// come — and it goes on being sent at the slower pace.
pub const UNKNOWNS_TOLD: u32 = 3;

/// Where a frozen write stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Sent; its outcome is awaited.
    Flying,
    /// Its outcome was lost: it is sent again after the pause.
    Resending,
    /// Refused with a conflict: the receipt read back tells whether it
    /// landed, and it is not sent while that is read.
    Confirming,
    /// The commit gate has seen a disappearance before the board has.
    WaitingForTeams,
}

/// A write frozen: what it carries, and to which of the board's revisions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flight {
    /// The request id the store keeps, made of the run, the workspace, the
    /// board's life and the write's number: never used twice.
    pub id: String,
    /// The store's generation it is sent under.
    pub generation: u64,
    /// The store's own id of the board it writes: the confirmed one's, or —
    /// for a board the store holds no row of — this write's id, the same on
    /// every send.
    pub board: String,
    /// The store's revision of the board it was computed against.
    pub expected_rev: i64,
    /// The revision the confirmed board covered, and the one this covers.
    pub from: u64,
    pub to: u64,
    pub change: BoardDiff,
    pub writers: std::collections::BTreeSet<String>,
    /// The board it carries the store to.
    pub target: Board,
    pub attempt: u32,
    pub phase: Phase,
}

/// Why what was taken is not saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "code")]
#[ts(export, export_to = "tasks/")]
pub enum NotSaved {
    Busy,
    DiskFull,
    Io { detail: String },
    /// The write's outcome is not known: it may have landed.
    Unknown,
    /// The workspace was forgotten: the store takes no write of it.
    Forgotten,
    /// The board would rewrite history the store holds — a broken invariant.
    Rewritten(HistoryRewritten),
    /// Writes kept meeting another's, round after round.
    Conflict,
    /// The board read back does not hold together.
    Unreadable(LoadFault),
    /// The store takes no write now: damaged, missing, written by a newer
    /// build, or not said yet. Its facts say which.
    ReadOnly,
    /// The store refused the write as malformed — a broken invariant; the
    /// world's words as data.
    Invalid { detail: String },
}

/// A write that did not land, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// The write it was.
    pub write: String,
    pub generation: u64,
    pub code: NotSaved,
}

impl NotSaved {
    /// Whether the board tries again what was not saved for this: the
    /// store's condition may clear, and a write whose outcome was lost is
    /// sent again; a forgotten workspace and a broken invariant are not
    /// tried again.
    pub fn retries(&self) -> bool {
        matches!(
            self,
            NotSaved::Busy
                | NotSaved::DiskFull
                | NotSaved::Io { .. }
                | NotSaved::Unknown
                | NotSaved::Conflict
                | NotSaved::Unreadable(_)
                | NotSaved::ReadOnly
        )
    }
}

impl Fault {
    /// Whether trying again may help (`NotSaved::retries`).
    pub(super) fn retries(&self) -> bool {
        self.code.retries()
    }
}

/// Why the store refused a write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteRefusal {
    Busy,
    DiskFull,
    Io { detail: String },
    Forgotten,
    /// It takes no write now; its facts say why.
    ReadOnly,
    /// The board's rows do not hold together.
    Inconsistent { detail: String },
    /// Malformed: a broken invariant, never tried again as it is.
    Invalid { detail: String },
}

impl WriteRefusal {
    /// Whether it says nothing of a send before this one: a refusal that
    /// may pass. One that is final — the workspace forgotten, a malformed
    /// write — is said of every send of the same bytes.
    fn passing(&self) -> bool {
        !matches!(self, WriteRefusal::Forgotten | WriteRefusal::Invalid { .. })
    }
}

/// How a write went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    /// It landed — now, or before, under the same id — and the board's
    /// revision in the store is `store_rev`.
    Applied { store_rev: i64 },
    Refused(WriteRefusal),
    /// The store's board is not the one the write was computed against, or
    /// would break one of its constraints: whose write landed is told by
    /// the receipt.
    Conflict,
    /// An assignment or writer is no longer admitted by Lifecycle.
    StaleTeams,
    /// The answer was lost, or the work failed: whether it landed is not known.
    Unknown,
    /// Refused on entry: the write was made for another file than the one
    /// in place, which is of `generation`. It did not land.
    Stale { generation: u64 },
}

/// The work a held board owes for its write: the write in flight, the
/// pause before sending it again, the read owed, and the pause before trying
/// again after a refusal.
pub(super) fn owed(held: &Held) -> keepdeck_fsm::Owed<Effect, super::Event> {
    let owed = keepdeck_fsm::Owed::nothing();
    let owed = match &held.flight {
        Some(flight) if flight.phase == Phase::Flying => owed.run(Effect::Write {
            id: flight.id.clone(),
            attempt: flight.attempt,
            generation: flight.generation,
            board: flight.board.clone(),
            expected_rev: flight.expected_rev,
            change: flight.change.clone(),
            writers: flight.writers.clone(),
        }),
        Some(flight) if flight.phase == Phase::Resending => {
            let pause = if stuck(held) { RETRY_AFTER } else { RESEND_AFTER };
            owed.after(pause, super::Event::Resend { id: flight.id.clone(), attempt: flight.attempt })
        }
        Some(_) | None => owed,
    };
    let owed = match &held.reread {
        Some(reread) => owed.run(Effect::Reread { generation: reread.generation, attempt: reread.attempt }),
        None => owed,
    };
    // A refusal waits for its pause — with no write in flight, or with one
    // held for its receipt to be read again.
    let confirming = held.flight.as_ref().is_some_and(|flight| flight.phase == Phase::Confirming);
    let held_back = (held.flight.is_none() || confirming) && held.reread.is_none();
    match &held.fault {
        Some(fault) if held_back && fault.retries() => {
            owed.after(RETRY_AFTER, super::Event::RetryDue { id: fault.write.clone() })
        }
        _ => owed,
    }
}

/// Freezes the next write when there is something to write, none in flight,
/// no refusal waiting for its pause, and a store that takes writes — and
/// answers what needs no write. The pause's end and a new intent let a
/// refusal go before they ask for a write: the last refusal does not tell
/// of the write that goes now.
pub(super) fn freeze(held: &mut Held, facts: &Facts, id: impl FnOnce() -> String, effects: &mut Vec<Effect>) {
    let waits = held.flight.is_some() || held.fault.is_some() || held.overlay.is_some() || held.reread.is_some();
    if waits || held.rev == held.saved || facts.store.read_only().is_some() {
        return;
    }
    match board_diff(&held.confirmed.board, &held.data) {
        Ok(Some(change)) => {
            let writers = held.unsaved.iter().filter_map(|u| u.actor.team().map(str::to_owned)).collect::<std::collections::BTreeSet<_>>();
            let targets = change.tasks.iter().filter_map(|row| row.task.team_id.as_ref());
            if targets.chain(&writers).any(|team| facts.teams.is_none() || facts.leaving.contains(team)) {
                return;
            }
            let id = id();
            let board = held.confirmed.id.clone().unwrap_or_else(|| id.clone());
            let expected_rev = held.confirmed.store_rev;
            let (from, to, target) = (held.saved, held.rev, held.data.clone());
            held.flight = Some(Flight { id, generation: facts.generation, board, expected_rev, from, to, change, writers, target, attempt: 0, phase: Phase::Flying });
        }
        // The changes taken cancel out: there is nothing to write.
        Ok(None) => {
            held.saved = held.rev;
            held.overlay_base = None;
            held.unsaved.clear();
            answer(held, None, effects);
        }
        Err(rewritten) => {
            let fault = Fault { write: id(), generation: facts.generation, code: NotSaved::Rewritten(rewritten) };
            tell_not_saved(held, held.rev, &fault.code, effects);
            held.fault = Some(fault);
        }
    }
}

/// Answers every waiter whose revision is now saved: `unsaved` tells why
/// it is not, when it is not.
pub(super) fn answer(held: &mut Held, unsaved: Option<&NotSaved>, effects: &mut Vec<Effect>) {
    let (saved, store_rev) = (held.saved, held.confirmed.store_rev);
    let (done, waiting): (Vec<Waiter>, Vec<Waiter>) = held.waiting.drain(..).partition(|waiter| waiter.rev <= saved);
    held.waiting = waiting;
    effects.extend(done.into_iter().map(|waiter| reply(waiter, store_rev, unsaved.cloned())));
}

/// Tells every waiter up to `to` that what it asked was taken and is not
/// saved: its intent stays to be written, and nobody waits on it any more.
pub(super) fn tell_not_saved(held: &mut Held, to: u64, code: &NotSaved, effects: &mut Vec<Effect>) {
    let store_rev = held.confirmed.store_rev;
    let (told, waiting): (Vec<Waiter>, Vec<Waiter>) = held.waiting.drain(..).partition(|waiter| waiter.rev <= to);
    held.waiting = waiting;
    effects.extend(told.into_iter().map(|waiter| reply(waiter, store_rev, Some(code.clone()))));
}

/// `waiter`'s answer, given while the store's board stands at `store_rev`.
pub(super) fn reply(waiter: Waiter, store_rev: i64, unsaved: Option<NotSaved>) -> Effect {
    let answer = Answer::Applied { rev: waiter.rev, store_rev, unsaved, tasks: waiter.tasks, not_carried: waiter.not_carried };
    Effect::Reply { ask: waiter.ask, answer }
}

/// The write `id` by `attempt` came back `outcome`, under `generation`.
/// Answers whether it was the flight's; a result of another write or
/// attempt changes nothing.
pub(super) fn wrote(held: &mut Held, facts: &Facts, id: &str, attempt: u32, generation: u64, outcome: WriteOutcome, effects: &mut Vec<Effect>) -> bool {
    let Some(flight) = held.flight.take_if(|flight| flight.id == id && flight.attempt == attempt && flight.phase == Phase::Flying) else {
        return false;
    };
    if generation < facts.generation {
        // Stale: done under a file since replaced, whatever it says. The
        // overlay owed to the new file writes all the board holds.
        held.unknowns = 0;
        return true;
    }
    match outcome {
        WriteOutcome::StaleTeams => {
            held.unknowns = 0;
            held.flight = Some(Flight { phase: Phase::WaitingForTeams, ..flight });
        }
        WriteOutcome::Conflict => {
            held.unknowns = 0;
            held.flight = Some(flight);
            super::reread::conflict(held);
        }
        WriteOutcome::Applied { store_rev } => {
            land(held, &flight, store_rev);
            held.saved = flight.to;
            held.unsaved.retain(|unsaved| unsaved.rev > flight.to);
            held.fault = None;
            held.unknowns = 0;
            held.rounds = 0;
            answer(held, None, effects);
        }
        // A send again after a lost outcome, refused for a reason that may
        // pass, says nothing of the first send: it may have landed. The
        // write stays unknown, and goes again under its id.
        WriteOutcome::Refused(refusal) if flight.attempt > 0 && refusal.passing() => lost(held, flight, effects),
        WriteOutcome::Refused(refusal) => {
            let code = match refusal {
                WriteRefusal::Busy => NotSaved::Busy,
                WriteRefusal::DiskFull => NotSaved::DiskFull,
                WriteRefusal::Io { detail } => NotSaved::Io { detail },
                WriteRefusal::Forgotten => NotSaved::Forgotten,
                WriteRefusal::ReadOnly => NotSaved::ReadOnly,
                WriteRefusal::Inconsistent { detail } => NotSaved::Unreadable(LoadFault::Inconsistent { detail }),
                WriteRefusal::Invalid { detail } => NotSaved::Invalid { detail },
            };
            let fault = Fault { write: flight.id.clone(), generation: flight.generation, code };
            // A refusal tried again after the pause holds back the callers
            // behind the write until then; a final one holds them back for
            // good, so they hear it too. What they asked stays held.
            let to = if fault.retries() { flight.to } else { held.rev };
            tell_not_saved(held, to, &fault.code, effects);
            held.unknowns = 0;
            held.fault = Some(fault);
        }
        WriteOutcome::Unknown => lost(held, flight, effects),
        // Refused for a file since replaced: it did not land, and the
        // overlay owed to the file in place writes all the board holds.
        WriteOutcome::Stale { .. } => held.unknowns = 0,
    }
    true
}

/// The write's outcome is not known: it goes again after the pause, and
/// once it is stuck, everyone waiting behind it hears so.
fn lost(held: &mut Held, flight: Flight, effects: &mut Vec<Effect>) {
    held.unknowns += 1;
    held.flight = Some(Flight { phase: Phase::Resending, ..flight });
    if stuck(held) {
        let rev = held.rev;
        tell_not_saved(held, rev, &NotSaved::Unknown, effects);
    }
}

/// Whether the write in flight has lost its outcome too often: it goes on
/// being sent at the slower pace, and every caller behind it — on its
/// revisions or after them — hears at once that it is not known to be saved.
pub(super) fn stuck(held: &Held) -> bool {
    held.unknowns >= UNKNOWNS_TOLD && held.flight.is_some()
}

/// Why a caller who comes now would wait with nothing to end the wait —
/// behind a write stuck with no outcome, or a refusal nothing tries again —
/// and so hears it at once; none when the board's work will answer it.
pub(super) fn held_back(held: &Held) -> Option<NotSaved> {
    match &held.fault {
        _ if stuck(held) => Some(NotSaved::Unknown),
        Some(fault) if !fault.retries() => Some(fault.code.clone()),
        Some(_) | None => None,
    }
}

/// A write left from a file since replaced, not in the air: its outcome
/// tells of no file the board writes to now, nor does a refusal under that
/// file. Both go, and the overlay owed to the new file writes all the board
/// holds.
pub(super) fn drop_stale(held: &mut Held, facts: &Facts) {
    if held.flight.as_ref().is_some_and(|flight| flight.generation < facts.generation && flight.phase != Phase::Flying) {
        held.flight = None;
        held.unknowns = 0;
    }
    if held.fault.as_ref().is_some_and(|fault| fault.generation < facts.generation) {
        held.fault = None;
    }
    // A read owed under the old file reads nothing the board needs now; its
    // late answer finds no read owed by its attempt.
    if held.reread.is_some_and(|owed| owed.generation < facts.generation) {
        held.reread = None;
    }
}

/// The pause after an unknown outcome is over: the same write goes again,
/// by its next attempt. Answers whether it was the flight's.
pub(super) fn resend(held: &mut Held, id: &str, attempt: u32) -> bool {
    match &mut held.flight {
        Some(flight) if flight.id == id && flight.attempt == attempt && flight.phase == Phase::Resending => {
            flight.attempt += 1;
            flight.phase = Phase::Flying;
            true
        }
        _ => false,
    }
}

/// The pause after a refusal is over: with no write in flight, the fault
/// is let go and what is held is written again. Answers whether it was the
/// fault's.
pub(super) fn retry_due(held: &mut Held, id: &str) -> bool {
    let Some(fault) = held.fault.take_if(|fault| fault.write == id) else {
        return false;
    };
    // The rounds' limit is a brake, not a stop: its pause over, a new
    // series of rounds may begin.
    if fault.code == NotSaved::Conflict {
        held.rounds = 0;
    }
    true
}

/// The confirmed board is now the write's target, at the store's revision
/// `store_rev`: every task it carried landed there, with what it appended.
fn land(held: &mut Held, flight: &Flight, store_rev: i64) {
    let landings: &mut BTreeMap<String, Landing> = &mut held.confirmed.landings;
    for write in &flight.change.tasks {
        let was = landings.remove(&write.task.uid);
        let (created, mut comments, mut log) = match was {
            Some(was) => (was.created, was.comments, was.log),
            None => (store_rev, Vec::new(), Vec::new()),
        };
        comments.extend(std::iter::repeat_n(store_rev, write.task.comments.len() - write.comments_from));
        log.extend(std::iter::repeat_n(store_rev, write.task.log.len() - write.log_from));
        landings.insert(write.task.uid.clone(), Landing { created, rev: store_rev, comments, log });
    }
    for uid in &flight.change.removed {
        landings.remove(uid);
    }
    held.overlay_base = None;
    held.confirmed.board = flight.target.clone();
    held.confirmed.id = Some(flight.board.clone());
    held.confirmed.store_rev = store_rev;
    held.confirmed.receipt = Some(flight.id.clone());
}
