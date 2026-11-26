//! Forgetting a workspace's board (§5 Forget, Dropped, Released): the
//! lifecycle asks, the board lets the write already in the store land,
//! cancels everything after it, and deletes its rows — through the live
//! store, made final once the store confirms under its lock that its file
//! did not change meanwhile, or cold, with no live store, final at once.

use keepdeck_fsm::{stay, to, Next};

use super::write::{tell_not_saved, NotSaved, Phase};
use super::{settle, Effect, Ended, Flight, Held, Stage, State};

/// A lifecycle command the board answers, by its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub u64);

/// What a forget command hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Forgot {
    /// The board's rows are gone.
    Dropped,
    /// They could not be deleted; trying again is the lifecycle's.
    Rejected { detail: String },
    /// This life of the board ended otherwise; a fresh one takes the command.
    Closed,
}

/// How the board's rows were deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleted {
    /// Through the live store: final once its file is confirmed unchanged.
    Live,
    /// With no live store: final as it is.
    Cold,
}

/// Why the board's rows were not deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropFault {
    /// Refused on entry: the delete was made for another file than the one
    /// in place, which is of `generation`. Nothing was deleted.
    Stale { generation: u64 },
    /// The store could not delete them; the world's words as data.
    Failed { detail: String },
}

/// A board being forgotten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forgetting {
    /// The write that had gone to the store when the forget came: it lands
    /// before the rows are deleted.
    pub flight: Option<Flight>,
    /// The commands to answer once the board is gone.
    pub commands: Vec<CommandId>,
    pub attempt: u32,
    /// Deleted through the live store under this generation: the release
    /// that makes it final is owed.
    pub deleted: Option<u64>,
}

/// The lifecycle forgot the workspace and asks the board gone. From a board
/// held, the write in flight lands and every caller still waiting hears
/// "not saved: the workspace closed". A forget at the end of a life is
/// answered by how it ended.
pub(super) fn forget(state: &State, command: CommandId) -> Next<State, Effect> {
    let mut effects = Vec::new();
    let forgetting = match &state.stage {
        Stage::Done { why } => {
            let outcome = if *why == Ended::Dropped { Forgot::Dropped } else { Forgot::Closed };
            return stay().run(Effect::AnswerCommand { command, outcome });
        }
        Stage::Forgetting(forgetting) => {
            let mut forgetting = Forgetting::clone(forgetting);
            forgetting.commands.push(command);
            forgetting
        }
        Stage::Loading { .. } | Stage::Unreadable { .. } => started(vec![command]),
        Stage::Ready(held) | Stage::Retiring { held, .. } => {
            let mut held = Held::clone(held);
            let rev = held.rev;
            tell_not_saved(&mut held, rev, &NotSaved::Forgotten, &mut effects);
            Forgetting { flight: held.flight.filter(|flight| flight.phase == Phase::Flying), ..started(vec![command]) }
        }
    };
    settle(State { stage: Stage::Forgetting(Box::new(forgetting)), ..state.clone() }, effects)
}

/// A board's forgetting, begun for `commands` — none yet for an instance
/// started for a forget, whose command comes as an event of its own.
pub(super) fn started(commands: Vec<CommandId>) -> Forgetting {
    Forgetting { flight: None, commands, attempt: 0, deleted: None }
}

/// The write that had gone to the store came back: whatever its outcome,
/// the rows can go now.
pub(super) fn landed(state: &State, id: &str, attempt: u32) -> Next<State, Effect> {
    let Stage::Forgetting(forgetting) = &state.stage else { return stay() };
    if !forgetting.flight.as_ref().is_some_and(|flight| flight.id == id && flight.attempt == attempt) {
        return stay();
    }
    to(State { stage: Stage::Forgetting(Box::new(Forgetting { flight: None, ..Forgetting::clone(forgetting) })), ..state.clone() })
}

/// The delete `attempt` under `generation` went `result`.
pub(super) fn dropped(state: &State, generation: u64, attempt: u32, result: Result<Deleted, DropFault>) -> Next<State, Effect> {
    let Stage::Forgetting(forgetting) = &state.stage else { return stay() };
    if forgetting.attempt != attempt || forgetting.deleted.is_some() {
        return stay();
    }
    let mut forgetting = Forgetting::clone(forgetting);
    // Deleted from a file since replaced, or refused for one: the file in
    // place may hold the rows — they are deleted again.
    let again = |mut forgetting: Forgetting| {
        forgetting.attempt += 1;
        to(State { stage: Stage::Forgetting(Box::new(forgetting)), ..state.clone() })
    };
    if generation < state.facts.generation {
        return again(forgetting);
    }
    match result {
        Ok(Deleted::Live) => {
            forgetting.deleted = Some(generation);
            to(State { stage: Stage::Forgetting(Box::new(forgetting)), ..state.clone() })
        }
        Ok(Deleted::Cold) => gone(state, forgetting.commands),
        Err(DropFault::Stale { .. }) => again(forgetting),
        // The rows could not be deleted: every command hears so, and the life
        // ends, its workspace still forgotten. Trying again is the
        // lifecycle's: its next forget hears this life closed and goes to a
        // fresh one — so a board that cannot be deleted holds nothing open,
        // a turn-off included.
        Err(DropFault::Failed { detail }) => {
            let effects = forgetting.commands.into_iter().map(|command| Effect::AnswerCommand { command, outcome: Forgot::Rejected { detail: detail.clone() } });
            effects.fold(to(State { stage: Stage::Done { why: Ended::Forgotten }, ..state.clone() }), Next::run)
        }
    }
}

/// The store answered the release `attempt`: its file is of `generation`.
/// The one the rows were deleted from — the board is gone. Another — they
/// are deleted again.
pub(super) fn released(state: &State, attempt: u32, generation: u64) -> Next<State, Effect> {
    let Stage::Forgetting(forgetting) = &state.stage else { return stay() };
    let Some(deleted) = forgetting.deleted.filter(|_| forgetting.attempt == attempt) else { return stay() };
    if generation == deleted {
        return gone(state, forgetting.commands.clone());
    }
    // The store told of its file under its lock: the next delete goes there,
    // whether or not the fact about it has come yet.
    let forgetting = Forgetting { deleted: None, attempt: forgetting.attempt + 1, ..Forgetting::clone(forgetting) };
    let mut next = State { stage: Stage::Forgetting(Box::new(forgetting)), ..state.clone() };
    super::facts::learned(&mut next, generation);
    to(next)
}

/// The board's rows are gone: its life ends, and every command hears so.
fn gone(state: &State, commands: Vec<CommandId>) -> Next<State, Effect> {
    let effects = commands.into_iter().map(|command| Effect::AnswerCommand { command, outcome: Forgot::Dropped });
    effects.fold(to(State { stage: Stage::Done { why: Ended::Dropped }, ..state.clone() }), Next::run)
}
