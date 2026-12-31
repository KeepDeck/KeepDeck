//! The lists as the app runs them, with a page that only listens.

use std::sync::Arc;
use std::time::Duration;

use keepdeck_model_catalog::infrastructure::doors::ModelCatalogs;
use keepdeck_model_catalog::infrastructure::page::Page;
use keepdeck_model_catalog::infrastructure::wire::{
    AgeForm, AnswerForm, CatalogForm, EffortForm, GapForm, PlaceForm, ReadAsk, ReadForm, RowForm, WantForm, WorkspaceForm,
};
use keepdeck_lifecycle_api::ModelChoice;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::time::Instant;

struct Listens(UnboundedSender<ReadAsk>);

impl Page for Listens {
    fn send(&self, ask: ReadAsk) {
        let _ = self.0.send(ask);
    }
}

fn place() -> PlaceForm {
    PlaceForm { agent: "alpha".into(), workspace: WorkspaceForm { id: "ws".into(), instance: "ws-1".into() }, cwd: "/repo".into() }
}

/// Every field a list may have, so one lost on the way is seen.
fn catalog() -> CatalogForm {
    let row = RowForm {
        id: "one".into(),
        label: "One".into(),
        version: Some("1.5".into()),
        description: Some("For long work".into()),
        resolved_id: Some("one-5".into()),
        efforts: vec![EffortForm { id: "low".into(), label: "Low".into(), description: Some("Thinks less".into()) }],
        default_effort: Some("low".into()),
    };
    CatalogForm { models: vec![row], default_id: Some("one".into()) }
}

/// The lists with a page that says `alpha` offers one, and what it is asked.
fn heard() -> (Arc<ModelCatalogs>, UnboundedReceiver<ReadAsk>) {
    let lists = Arc::new(ModelCatalogs::start());
    let (asked, asks) = unbounded_channel();
    lists.subscribe(Arc::new(Listens(asked)));
    lists.source("alpha".into(), true);
    (lists, asks)
}

#[tokio::test(start_paused = true)]
async fn an_ask_waits_for_the_page_and_gets_the_list_it_read() {
    let (lists, mut asks) = heard();
    let asking = tokio::spawn({
        let lists = Arc::clone(&lists);
        let choice = ModelChoice { id: "one".into(), effort: Some("max".into()) };
        async move { lists.ask(place(), WantForm::Settled, Some(choice), None).await }
    });
    let read = asks.recv().await.expect("the page is asked");
    assert_eq!(read.place, place());
    assert!(!asking.is_finished());
    lists.read_ended(read.attempt, Some(ReadForm { catalog: catalog(), version: Some("1".into()) }));
    assert_eq!(asking.await.unwrap(), AnswerForm::Ready { catalog: catalog(), age: AgeForm::Fresh, gap: Some(GapForm::Effort) });
}

#[tokio::test(start_paused = true)]
async fn a_page_that_never_answers_fails_the_ask_after_45_seconds() {
    let (lists, _asks) = heard();
    let began = Instant::now();
    assert_eq!(lists.ask(place(), WantForm::Held, None, None).await, AnswerForm::Failed);
    assert_eq!(began.elapsed(), Duration::from_secs(45));
}

#[tokio::test(start_paused = true)]
async fn without_a_page_an_ask_fails_at_once() {
    let lists = ModelCatalogs::start();
    lists.source("alpha".into(), true);
    let began = Instant::now();
    assert_eq!(lists.ask(place(), WantForm::Held, None, None).await, AnswerForm::Failed);
    assert_eq!(began.elapsed(), Duration::ZERO);
}
