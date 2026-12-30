//! The lists as the app holds them: the machine running, and what may be told
//! and asked of it.

use std::sync::Arc;

use keepdeck_fsm_runtime::request::{PendingReplies, Requester, Response};
use keepdeck_fsm_runtime::Runtime;
use keepdeck_lifecycle_api::ModelChoice;

use super::handler::Handler;
use super::now;
use super::page::{Page, Pages};
use super::wire::{AnswerForm, PlaceForm, ReadForm, WantForm};
use crate::domain::lists::{update, work, Answer, AskId, Event, State};

/// The lists of models of this run. Nothing of them outlives it.
pub struct ModelCatalogs {
    machine: Requester<State, Event, AskId, Answer>,
    pages: Arc<Pages>,
}

impl ModelCatalogs {
    /// Call where a tokio runtime is entered.
    pub fn start() -> ModelCatalogs {
        let pages = Arc::new(Pages::default());
        let answers = PendingReplies::default();
        let handler = Handler { pages: Arc::clone(&pages), answers: answers.clone() };
        let machine = Runtime::start(State::default(), update, work, handler);
        ModelCatalogs { machine: Requester::new(machine, answers, AskId), pages }
    }

    /// The page from now on. It tells which agents offer a list after this:
    /// what the last one told is forgotten.
    pub fn subscribe(&self, page: Arc<dyn Page>) {
        self.machine.send(Event::PageAnew);
        self.pages.subscribe(page);
    }

    /// The agent offers a list, for the first time or by another plugin
    /// build; or offers none any more.
    pub fn source(&self, agent: String, declared: bool) {
        self.machine.send(if declared { Event::Declared { agent } } else { Event::Gone { agent } });
    }

    /// The read of the attempt named ended: with a list, or without.
    pub fn read_ended(&self, attempt: u64, read: Option<ReadForm>) {
        self.machine.send(Event::Read { attempt, answer: read.map(Into::into), now: now() });
    }

    /// The agent's models at `place`, and what they lack of `choice`;
    /// `version` is its CLI's, where it is known without asking the CLI. A
    /// machine that is gone reads nothing.
    pub async fn ask(&self, place: PlaceForm, want: WantForm, choice: Option<ModelChoice>, version: Option<String>) -> AnswerForm {
        let asked =
            self.machine.request(|ask| Event::Asked { ask, place: place.into(), want: want.into(), choice, version, now: now() });
        match asked.await {
            Response::Replied(answer) => answer.into(),
            Response::NotSent | Response::Unanswered => AnswerForm::Failed,
        }
    }
}
