//! One inline role machine for each terminal. Terminal ids are assigned
//! once per app run. A pane that restarts gets a different one.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::domain::session::{update, Coverage, Delivery, Event, State};
use keepdeck_fsm_runtime::step;

#[derive(Default)]
pub struct RoleSessions(Mutex<HashMap<u64, State>>);

impl RoleSessions {
    /// Check the live terminal under the same lock as retirement. A late
    /// report cannot recreate an entry after the terminal has ended.
    pub fn send(
        &self,
        id: u64,
        is_live: impl FnOnce() -> bool,
        coverage: Coverage,
        event: Event,
        installed: bool,
    ) -> Option<Delivery> {
        let mut sessions = self.0.lock().unwrap();
        if !is_live() {
            return None;
        }
        let state = sessions
            .entry(id)
            .or_insert_with(|| State::launch(coverage));
        step(state, (event, installed), update).into_iter().next()
    }

    pub fn ended(&self, id: u64) {
        self.0.lock().unwrap().remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::session::Form;

    fn ask() -> Event {
        Event::Observe {
            conversation: None,
            compacted: false,
            tokens: None,
            installed: None,
            can_deliver: true,
        }
    }

    #[test]
    fn replies_belong_to_the_terminal_that_asked_even_when_a_pane_restarts() {
        let sessions = RoleSessions::default();
        let send = |id, live, event| sessions.send(id, || live, Coverage::History, event, false);
        let first = send(1, true, ask()).unwrap();
        sessions.ended(1);
        let next = send(2, true, ask()).unwrap();
        assert_eq!(first, next);
        send(
            1,
            false,
            Event::Replied {
                number: first.number,
                delivered: true,
            },
        );
        assert_eq!(send(2, true, ask()), None);
        send(
            2,
            true,
            Event::Replied {
                number: next.number,
                delivered: false,
            },
        );
        assert_eq!(send(2, true, ask()).unwrap().form, Form::Full);
        sessions.ended(2);
        assert!(sessions.0.lock().unwrap().is_empty());
    }
}
