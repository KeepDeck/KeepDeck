//! The synchronous side of the PTY admission gate. Revocation must be
//! visible before the exit callback returns, even on a delivery thread.
use crate::domain::client::{update, Effect, Event, State};
use keepdeck_lifecycle_api::{PaneId, SessionId};
use std::sync::Mutex;
use tokio::sync::Notify;

pub struct Activation {
    pub pane: PaneId,
    state: Mutex<State>,
    ready: Notify,
    owner: Box<dyn Fn(SessionId) -> Option<PaneId> + Send + Sync>,
}

impl Activation {
    pub fn new(
        pane: PaneId,
        owner: impl Fn(SessionId) -> Option<PaneId> + Send + Sync + 'static,
    ) -> Self {
        Self {
            pane,
            state: Mutex::new(State::Pending),
            ready: Notify::new(),
            owner: Box::new(owner),
        }
    }

    fn send(&self, event: Event) {
        let effects = keepdeck_fsm_runtime::step(&mut *self.state.lock().unwrap(), event, update);
        for Effect::Wake in effects {
            self.ready.notify_one();
        }
    }

    pub fn activate(&self, id: SessionId) {
        self.send(Event::Register(id));
    }

    pub fn revoke(&self) {
        self.send(Event::Revoke);
    }

    pub fn pending(&self) -> bool {
        *self.state.lock().unwrap() == State::Pending
    }

    pub fn revoked(&self) -> bool {
        *self.state.lock().unwrap() == State::Revoked
    }

    pub fn live(&self) -> bool {
        let State::Registered(id) = *self.state.lock().unwrap() else {
            return false;
        };
        // Read the PTY snapshot without holding our lock, then check again
        // in case the subscription was revoked while reading it.
        let owner = (self.owner)(id);
        self.state.lock().unwrap().live(self.pane, id, owner)
    }

    /// The launch socket has exactly one waiter.
    pub async fn admitted(&self) -> bool {
        if self.pending() {
            self.ready.notified().await;
        }
        self.live()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn cancellation_releases_a_waiter_and_cannot_be_undone() {
        let gate = Activation::new(PaneId(1), |_| Some(PaneId(1)));
        let mut waiting = std::pin::pin!(gate.admitted());
        tokio::select! {
            biased;
            _ = &mut waiting => panic!("released before registration"),
            _ = tokio::task::yield_now() => {}
        }
        gate.revoke();
        gate.activate(SessionId(2));
        assert!(!waiting.await);
        assert!(gate.revoked());
    }
}
