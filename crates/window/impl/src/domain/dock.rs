//! One tool window. A close is complete only once the window is gone.
//! An opening names the entire lifetime, including callbacks after teardown.

use keepdeck_fsm::{stay, to, Next};

#[derive(Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Opening {
        id: String,
        cancelled: bool,
    },
    Open(String),
    Closing(String),
}

impl State {
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Idle => None,
            Self::Opening { id, .. } | Self::Open(id) | Self::Closing(id) => Some(id),
        }
    }
}

pub enum Event {
    Open(String),
    Built(String),
    BuildFailed(String),
    Close(String),
    Destroyed(String),
    DestroyFailed(String),
    OwnerGone,
    Menu {
        main_focused: bool,
        child_focused: Option<String>,
        close: bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Build,
    Ready(String),
    Destroy(String),
    Closed(String),
    Refused(String),
    ForwardMenu,
}

fn close(state: &State, id: String) -> Next<State, Effect> {
    if state.id() != Some(id.as_str()) {
        // The proxy was refused or has already disappeared. Acknowledge
        // only this request, without disturbing another opening.
        return stay().run(Effect::Closed(id));
    }
    match state {
        State::Opening { .. } => to(State::Opening {
            id,
            cancelled: true,
        }),
        State::Open(_) => to(State::Closing(id.clone())).run(Effect::Destroy(id)),
        State::Idle | State::Closing(_) => stay(),
    }
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    match event {
        Event::Open(id) => match state {
            State::Idle => to(State::Opening {
                id,
                cancelled: false,
            })
            .run(Effect::Build),
            _ => stay(),
        },
        Event::Built(id) => match state {
            State::Opening {
                id: owner,
                cancelled,
            } if owner == &id => {
                if *cancelled {
                    to(State::Closing(id.clone())).run(Effect::Destroy(id))
                } else {
                    to(State::Open(id.clone())).run(Effect::Ready(id))
                }
            }
            _ if state.id() != Some(id.as_str()) => stay().run(Effect::Destroy(id)),
            _ => stay(),
        },
        Event::BuildFailed(id) => match state {
            State::Opening { id: owner, .. } if owner == &id => {
                to(State::Idle).run(Effect::Closed(id))
            }
            _ => stay(),
        },
        Event::Close(id) => close(state, id),
        Event::Destroyed(id) => {
            if state.id() == Some(id.as_str()) {
                to(State::Idle).run(Effect::Closed(id))
            } else {
                stay()
            }
        }
        Event::DestroyFailed(id) => match state {
            State::Closing(owner) if owner == &id => {
                to(State::Open(id.clone())).run(Effect::Refused(id))
            }
            _ => stay(),
        },
        Event::OwnerGone => match state.id() {
            Some(id) => close(state, id.to_owned()),
            None => stay(),
        },
        Event::Menu {
            main_focused,
            child_focused,
            close: closing,
        } => {
            if let Some(id) = child_focused {
                if closing && state.id() == Some(id.as_str()) {
                    return close(state, id);
                }
                stay()
            } else if main_focused {
                stay().run(Effect::ForwardMenu)
            } else {
                stay()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(state: &mut State, event: Event) -> Vec<Effect> {
        let next = update(state, event);
        if let Some(value) = next.state {
            *state = value;
        }
        next.effects
    }

    fn opened() -> State {
        let mut state = State::Idle;
        assert_eq!(send(&mut state, Event::Open("a".into())), [Effect::Build]);
        assert_eq!(
            send(&mut state, Event::Built("a".into())),
            [Effect::Ready("a".into())]
        );
        state
    }

    #[test]
    fn cancellation_during_build_destroys_only_that_opening() {
        let mut state = State::Idle;
        assert_eq!(send(&mut state, Event::Open("a".into())), [Effect::Build]);
        assert!(send(&mut state, Event::Close("a".into())).is_empty());
        assert_eq!(
            send(&mut state, Event::Built("a".into())),
            [Effect::Destroy("a".into())]
        );
        assert!(send(&mut state, Event::Open("b".into())).is_empty());
        assert!(send(&mut state, Event::Close("a".into())).is_empty());
        assert_eq!(
            send(&mut state, Event::Destroyed("a".into())),
            [Effect::Closed("a".into())]
        );
        assert_eq!(send(&mut state, Event::Open("b".into())), [Effect::Build]);
        assert!(send(&mut state, Event::Destroyed("a".into())).is_empty());
        assert_eq!(
            send(&mut state, Event::Built("a".into())),
            [Effect::Destroy("a".into())]
        );
        assert_eq!(state.id(), Some("b"));
    }

    #[test]
    fn failures_leave_the_last_working_destination() {
        let mut state = State::Idle;
        assert_eq!(send(&mut state, Event::Open("a".into())), [Effect::Build]);
        assert_eq!(
            send(&mut state, Event::BuildFailed("a".into())),
            [Effect::Closed("a".into())]
        );
        assert_eq!(state, State::Idle);
        let mut state = opened();
        assert_eq!(
            send(&mut state, Event::OwnerGone),
            [Effect::Destroy("a".into())]
        );
        assert_eq!(
            send(&mut state, Event::DestroyFailed("a".into())),
            [Effect::Refused("a".into())]
        );
        assert_eq!(state, State::Open("a".into()));
        assert!(send(&mut state, Event::Open("b".into())).is_empty());
        assert_eq!(
            send(&mut state, Event::Destroyed("a".into())),
            [Effect::Closed("a".into())]
        );
        assert_eq!(state, State::Idle);
    }

    #[test]
    fn only_a_focused_main_window_gets_deck_shortcuts() {
        let mut state = opened();
        let menu = |main_focused, child_focused: bool, close| Event::Menu {
            main_focused,
            child_focused: child_focused.then(|| "a".into()),
            close,
        };
        assert_eq!(
            send(&mut state, menu(true, false, false)),
            [Effect::ForwardMenu]
        );
        assert!(send(&mut state, menu(false, false, false)).is_empty());
        assert!(send(&mut state, menu(false, true, false)).is_empty());
        assert_eq!(
            send(&mut state, menu(false, true, true)),
            [Effect::Destroy("a".into())]
        );
        assert!(send(&mut state, menu(false, true, true)).is_empty());
    }
}
