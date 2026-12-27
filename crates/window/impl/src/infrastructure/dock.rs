//! WebKit requires a synchronous answer. Only the transition holds the lock.
//! Window creation, destruction and notifications can re-enter this adapter.
use std::sync::Mutex;

use crate::domain::dock::{update, Effect, Event, State};

#[derive(Default)]
pub struct DockWindow(Mutex<State>);

impl DockWindow {
    pub fn id(&self) -> Option<String> {
        self.0.lock().unwrap().id().map(str::to_owned)
    }

    pub fn send(&self, event: Event) -> Option<Effect> {
        let mut state = self.0.lock().unwrap();
        let effects = keepdeck_fsm_runtime::step(&mut *state, event, update);
        debug_assert!(effects.len() <= 1);
        effects.into_iter().next()
    }
}
