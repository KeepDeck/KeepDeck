//! The boards' links to the lifecycle machine, both ways. What the
//! lifecycle says of each workspace whose board the registry follows: the
//! lifecycle's own question answers it (`queries::board_facts`), and each
//! change of the answer goes to the one board it is about. And the
//! lifecycle's commands to the boards, carried to the registry and answered
//! back — the app carries them in Rust (`lifecycle::CARRIED`).

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use keepdeck_fsm_runtime::request::Response;
use keepdeck_fsm_runtime::At;
use keepdeck_lifecycle::domain::command::{Cmd, Outcome, Owner, Why};
use keepdeck_lifecycle::domain::ids::{CommandId, WorkspaceId};
use keepdeck_lifecycle::domain::machine::queries::board_facts;
use keepdeck_lifecycle::domain::machine::snapshot::{due_commands, Due};
use keepdeck_lifecycle::domain::machine::State;
use keepdeck_tasks::domain::machine::Forgot;
use keepdeck_tasks::infrastructure::board::registry::{Registry, WorkspaceFacts, Workspaces};
use tokio::sync::watch;

/// Each followed workspace's facts, off the lifecycle machine's states.
pub struct LifecycleWorkspaces {
    states: watch::Receiver<At<State>>,
    /// Under one lock with the follower's pass, so a workspace followed
    /// starts on the state the pass after it is measured against.
    followed: Mutex<HashMap<String, watch::Sender<WorkspaceFacts>>>,
}

impl LifecycleWorkspaces {
    /// Follows the machine's `states` from now, until the machine is gone:
    /// each followed workspace hears each change of its own facts, and of
    /// no other's. Call where a tokio runtime is entered.
    pub fn start(states: watch::Receiver<At<State>>) -> Arc<LifecycleWorkspaces> {
        let workspaces = Arc::new(LifecycleWorkspaces { states, followed: Mutex::default() });
        tokio::spawn(Arc::clone(&workspaces).follow_all());
        workspaces
    }

    fn followed(&self) -> MutexGuard<'_, HashMap<String, watch::Sender<WorkspaceFacts>>> {
        self.followed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn follow_all(self: Arc<Self>) {
        let mut states = self.states.clone();
        // The machine gone, its stream ends, and this with it.
        while states.changed().await.is_ok() {
            let followed = self.followed();
            let at = states.borrow_and_update();
            for (ws, sender) in followed.iter() {
                let now = facts_of(&at.value, ws);
                sender.send_if_modified(|facts| {
                    let changed = *facts != now;
                    *facts = now;
                    changed
                });
            }
        }
    }
}

impl Workspaces for LifecycleWorkspaces {
    fn follow(&self, ws: &str) -> watch::Receiver<WorkspaceFacts> {
        let mut followed = self.followed();
        let sender = followed.entry(ws.to_string()).or_insert_with(|| watch::Sender::new(facts_of(&self.states.borrow().value, ws)));
        sender.subscribe()
    }
}

/// Where a command's answer goes: the lifecycle machine.
pub type Answer = Arc<dyn Fn(CommandId, Outcome) + Send + Sync>;

/// Carries the lifecycle's commands to the boards, from its `states`: each
/// one due carried once in this run, in a task of its own — a forget waits
/// on its board and on no other command. With no store (no home to keep it
/// in) there is no board to carry them to, and nothing to forget: each is
/// done at once. Ends with the machine.
pub fn carry_boards(mut states: watch::Receiver<At<State>>, registry: Option<Registry>, answer: Answer) {
    tokio::spawn(async move {
        let mut carrying = Carrying::default();
        loop {
            let pending = carrying.take(due_commands(&states.borrow_and_update().value));
            for due in pending {
                dispatch(due, registry.clone(), Arc::clone(&answer));
            }
            if states.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The boards' commands being carried, by name: each is carried once, and
/// let go of once it is no longer due.
#[derive(Default)]
struct Carrying(BTreeSet<CommandId>);

impl Carrying {
    /// Of `due`, the boards' commands not carried yet.
    fn take<'a>(&mut self, due: impl Iterator<Item = (CommandId, &'a Cmd)>) -> Vec<Due> {
        let mut next = BTreeSet::new();
        let mut pending = Vec::new();
        for (id, cmd) in due {
            if cmd.owner() == Owner::Boards && next.insert(id) && !self.0.contains(&id) {
                pending.push(Due { id, owner: Owner::Boards, cmd: cmd.clone() });
            }
        }
        self.0 = next;
        pending
    }
}

/// `due` carried in a task of its own, and answered: a command held up holds
/// up no other.
fn dispatch(due: Due, registry: Option<Registry>, answer: Answer) {
    tokio::spawn(answered(due.id, outcome_of(due.cmd, registry), answer));
}

/// `work`'s outcome answered for the command `id` — refused, as failed,
/// when the work panicked.
async fn answered(id: CommandId, work: impl Future<Output = Outcome> + Send + 'static, answer: Answer) {
    let outcome = tokio::spawn(work).await.unwrap_or_else(|_| refused("failed", None));
    answer(id, outcome);
}

/// Only workspace removal forgets a board. Acknowledge legacy team
/// cleanup commands without deleting data. The board releases assignments
/// when Lifecycle confirms which teams remain.
async fn outcome_of(cmd: Cmd, registry: Option<Registry>) -> Outcome {
    let applied = Outcome::Applied { revision: None };
    match cmd {
        Cmd::ForgetBoards { workspace } => match registry {
            Some(registry) => forgotten(&workspace, registry.forget(&workspace.0).await),
            None => applied,
        },
        Cmd::DeleteTeamTasks { .. } | Cmd::RetainTeams { .. } => applied,
        other => refused("wrongOwner", Some(serde_json::to_value(&other).map(|cmd| cmd["kind"].clone()).unwrap_or_default())),
    }
}

/// What a forget of the boards of `workspace` answers: applied only once
/// its rows are gone; refused, as failed, however else it went — the close
/// it is for never settles on rows still there.
fn forgotten(workspace: &WorkspaceId, response: Response<Forgot>) -> Outcome {
    match response {
        Response::Replied(Forgot::Dropped) => Outcome::Applied { revision: None },
        Response::Replied(Forgot::Rejected) => {
            log::warn!("tasks: the boards of {} were not forgotten — their rows stay", workspace.0);
            refused("failed", None)
        }
        Response::Replied(Forgot::Closed) | Response::NotSent | Response::Unanswered => refused("failed", None),
    }
}

/// An owner's refusal of `kind`, as the page words owners' refusals.
fn refused(kind: &str, command: Option<serde_json::Value>) -> Outcome {
    let mut why = serde_json::json!({ "kind": kind });
    if let Some(command) = command {
        why["command"] = command;
    }
    Outcome::Rejected { why: Why(why) }
}

fn facts_of(state: &State, ws: &str) -> WorkspaceFacts {
    let facts = board_facts(state, &WorkspaceId(ws.to_string()));
    WorkspaceFacts { leaving: facts.leaving.into_iter().map(|id| id.0).collect(), teams: facts.teams.map(|teams| teams.into_iter().map(|team| team.0).collect::<BTreeSet<_>>()), forgotten: facts.forgotten }
}

#[cfg(test)]
mod tests;
