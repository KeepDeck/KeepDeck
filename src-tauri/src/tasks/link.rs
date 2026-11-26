//! The boards' links to the lifecycle machine: what the lifecycle says of
//! each workspace whose board the registry follows. The lifecycle's own
//! question answers it (`queries::board_facts`); this carries the answer,
//! each change of it to the one board it is about.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use keepdeck_fsm_runtime::At;
use keepdeck_lifecycle::domain::ids::WorkspaceId;
use keepdeck_lifecycle::domain::machine::queries::board_facts;
use keepdeck_lifecycle::domain::machine::State;
use keepdeck_tasks::infrastructure::board::registry::{WorkspaceFacts, Workspaces};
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

fn facts_of(state: &State, ws: &str) -> WorkspaceFacts {
    let facts = board_facts(state, &WorkspaceId(ws.to_string()));
    WorkspaceFacts { teams: facts.teams.map(|teams| teams.into_iter().map(|team| team.0).collect::<BTreeSet<_>>()), forgotten: facts.forgotten }
}

#[cfg(test)]
mod tests;
