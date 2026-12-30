//! The lifecycle machine, for whoever requests of it: request-reply over its
//! events, on the framework's own (`keepdeck_fsm_runtime::request`). The
//! machine names its correlation id (`AskId`) and replies with
//! `Effect::Answer`; the handler completes the pending reply by that id. What
//! the caller heard reaches the webview as `Reply`.

use crate::domain::ids::{AskId, PermitId};
use crate::domain::machine::{Event, State};
use crate::domain::model::{Answer, Reply};
use keepdeck_fsm_runtime::request::{self, Response};

/// The running machine, for its requests and the events it is told.
pub type Requester = request::Requester<State, Event, AskId, Answer>;

/// Lives in the blocking worker, so dropping the caller's future cannot
/// release a checkout while the worker is still writing or cleaning up.
pub struct Writing<'a> {
    pub machine: &'a Requester,
    pub permit: PermitId,
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        self.machine.send(Event::WriteEnded { permit: self.permit });
    }
}

/// The replies still awaited: the requester registers them, the handler
/// completes them.
pub type PendingReplies = request::PendingReplies<AskId, Answer>;

/// What a request heard, as the webview reads it.
pub fn reply(response: Response<Answer>) -> Reply {
    match response {
        Response::Replied(answer) => Reply::Answered { answer },
        Response::NotSent => Reply::Unavailable,
        Response::Unanswered => Reply::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two silences are told apart on the wire: one means nothing was
    /// done, the other that the next launch settles it.
    #[test]
    fn each_response_reaches_the_webview_as_its_own_reply() {
        let booted = Answer::Booted { finishing: Vec::new() };
        assert_eq!(reply(Response::Replied(booted.clone())), Reply::Answered { answer: booted });
        assert_eq!(reply(Response::NotSent), Reply::Unavailable);
        assert_eq!(reply(Response::Unanswered), Reply::Unknown);
    }
}
