//! A parked request, from admission to its one synchronous effect.
//! Discovery never supplies authority for a subsequent call.
use keepdeck_fsm::{stay, to, Next};
use std::time::Duration;

/// Facts from the resource owner, never deserialized from the page or client.
/// The owner advances generation on every change of access (including
/// removal and re-grant), resource replacement or activation change.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grant {
    pub pane: String,
    pub session: u64,
    pub workspace: String,
    pub instance: String,
    pub team: String,
    pub role: String,
    pub role_id: Option<String>,
    pub resource: String,
    pub generation: u64,
}

pub(crate) enum State {
    New,
    Waiting(Option<Box<Grant>>),
    Closed,
}

pub(crate) enum Event<'a> {
    Begin {
        pane: &'a str,
        session: Option<u64>,
        protected: bool,
        remaining: Duration,
        grant: Option<Box<Grant>>,
    },
    Complete {
        current: Option<&'a Grant>,
        remaining: Duration,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Park,
    Deliver,
}

pub(crate) fn update(state: &State, event: Event<'_>) -> Next<State, Effect> {
    match (state, event) {
        (
            State::New,
            Event::Begin {
                pane,
                session,
                protected,
                remaining,
                grant,
            },
        ) => {
            let admitted = match &grant {
                None => !protected,
                Some(g) => {
                    protected
                        && g.pane == pane
                        && Some(g.session) == session
                        && [
                            pane,
                            &g.workspace,
                            &g.instance,
                            &g.team,
                            &g.role,
                            &g.resource,
                        ]
                        .iter()
                        .all(|s| !s.is_empty())
                }
            };
            if admitted && !remaining.is_zero() {
                to(State::Waiting(grant)).run(Effect::Park)
            } else {
                to(State::Closed)
            }
        }
        (State::Waiting(initial), Event::Complete { current, remaining }) => {
            if !remaining.is_zero() && initial.as_deref() == current {
                to(State::Closed).run(Effect::Deliver)
            } else {
                to(State::Closed)
            }
        }
        _ => stay(),
    }
}
