//! The machine's handler: a read is asked of the page, an answer goes to
//! whoever waits for it.

use std::sync::Arc;

use keepdeck_fsm_runtime::request::PendingReplies;
use keepdeck_fsm_runtime::{Effects, Events};

use super::now;
use super::page::Pages;
use super::wire::ReadAsk;
use crate::domain::lists::{Answer, AskId, Effect, Event};

pub struct Handler {
    pub pages: Arc<Pages>,
    pub answers: PendingReplies<AskId, Answer>,
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            // How long the page may take is the machine's to bound.
            Effect::Read { attempt, place } => {
                if !self.pages.ask(ReadAsk { attempt, place: place.into() }) {
                    events.send(Event::Read { attempt, answer: None, now: now() });
                }
            }
            // A caller that stopped waiting is no one to tell.
            Effect::Answer { ask, answer } => {
                self.answers.complete(ask, answer);
            }
        }
    }
}
