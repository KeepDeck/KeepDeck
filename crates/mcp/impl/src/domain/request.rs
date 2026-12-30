//! An admitted call has separate gates for the owner action and the reply.
//! Discovery never supplies authority for a subsequent call.
use keepdeck_fsm::{stay, to, Next};
use std::sync::Arc;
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
    Waiting(Arc<Grant>),
    Ready(Option<Arc<Grant>>),
    Closed,
}

pub(crate) enum Event<'a> {
    Begin {
        pane: &'a str,
        session: Option<u64>,
        protected: bool,
        remaining: Duration,
        grant: Option<Arc<Grant>>,
    },
    Check {
        step: Step,
        current: Option<&'a Grant>,
        remaining: Duration,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Execute,
    Deliver,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Park,
    Run(Step),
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
                to(match grant {
                    Some(grant) => State::Waiting(grant),
                    None => State::Ready(None),
                })
                .run(Effect::Park)
            } else {
                to(State::Closed)
            }
        }
        (_, Event::Check { remaining, .. }) if remaining.is_zero() => to(State::Closed),
        (
            State::Waiting(initial),
            Event::Check {
                step: Step::Execute,
                current,
                ..
            },
        ) if Some(initial.as_ref()) == current => {
            to(State::Ready(Some(initial.clone()))).run(Effect::Run(Step::Execute))
        }
        (
            State::Ready(initial),
            Event::Check {
                step: Step::Deliver,
                current,
                ..
            },
        ) if initial.as_deref() == current => to(State::Closed).run(Effect::Run(Step::Deliver)),
        (_, Event::Check { .. }) => to(State::Closed),
        _ => stay(),
    }
}
