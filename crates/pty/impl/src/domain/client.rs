//! A service may discover tools before a PTY exists. Only the first session
//! admitted for the pane may use them. Loss of the subscription is final.
use keepdeck_fsm::{stay, to, Next};
use keepdeck_lifecycle_api::{PaneId, SessionId};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum State {
    Pending,
    Registered(SessionId),
    Revoked,
}

pub(crate) enum Event {
    Register(SessionId),
    Revoke,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Effect {
    Wake,
}

pub(crate) fn update(state: &State, event: Event) -> Next<State, Effect> {
    match event {
        Event::Register(id) if *state == State::Pending => {
            to(State::Registered(id)).run(Effect::Wake)
        }
        Event::Revoke if *state != State::Revoked => to(State::Revoked).run(Effect::Wake),
        Event::Register(_) | Event::Revoke => stay(),
    }
}

impl State {
    pub fn live(self, pane: PaneId, session: SessionId, owner: Option<PaneId>) -> bool {
        self == State::Registered(session) && owner == Some(pane)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registration_is_exclusive_and_revocation_wins_in_either_order() {
        let id = SessionId(5);
        let pane = PaneId(1);
        let register = Event::Register(id);
        assert!(!State::Pending.live(pane, id, Some(pane)));
        let opened = update(&State::Pending, register);
        assert_eq!(opened.effects, [Effect::Wake]);
        let active = opened.state.unwrap();
        assert!(active.live(pane, id, Some(pane)));
        assert!(!active.live(pane, SessionId(6), Some(pane)));
        assert!(!active.live(pane, id, None));
        assert!(!active.live(pane, id, Some(PaneId(2))));
        assert_eq!(update(&active, Event::Register(SessionId(6))), stay());
        for state in [State::Pending, active] {
            let closed = update(&state, Event::Revoke);
            assert_eq!(closed.effects, [Effect::Wake]);
            assert_eq!(closed.state, Some(State::Revoked));
            assert_eq!(update(&State::Revoked, Event::Register(id)), stay());
            assert!(!State::Revoked.live(pane, id, Some(pane)));
        }
    }
}
