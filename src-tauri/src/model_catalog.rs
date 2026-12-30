//! The agents' models' doors for the page: what only it can do — call a
//! plugin — asked of it down one channel, and the lists it may ask for. The
//! lists, and every rule of when one is read, are `keepdeck-model-catalog`.

use std::sync::Arc;

use keepdeck_model_catalog::infrastructure::doors::ModelCatalogs;
use keepdeck_model_catalog::infrastructure::page::Page;
use keepdeck_model_catalog::infrastructure::wire::{AnswerForm, PlaceForm, ReadAsk, ReadForm, WantForm};
use keepdeck_lifecycle_api::ModelChoice;
use tauri::ipc::Channel;
use tauri::State;

/// The page's end of the reads' channel. A page gone is no failure: the next
/// page subscribes anew.
struct PageChannel(Channel<ReadAsk>);

impl Page for PageChannel {
    fn send(&self, ask: ReadAsk) {
        let _ = self.0.send(ask);
    }
}

/// The page's channel for the reads it is asked for. It tells which agents
/// offer a list after this: what a page before it told is forgotten.
#[tauri::command]
pub fn model_catalog_subscribe(lists: State<ModelCatalogs>, on_ask: Channel<ReadAsk>) {
    lists.subscribe(Arc::new(PageChannel(on_ask)));
}

/// The agent offers a list of models, for the first time or by another plugin
/// build; or offers none any more.
#[tauri::command]
pub fn model_catalog_source(lists: State<ModelCatalogs>, agent: String, declared: bool) {
    lists.source(agent, declared);
}

/// The read asked for by this attempt ended: with a list, or without.
#[tauri::command]
pub fn model_catalog_read_ended(lists: State<ModelCatalogs>, attempt: u64, read: Option<ReadForm>) {
    lists.read_ended(attempt, read);
}

/// The agent's models at this place, and what they lack of `choice`;
/// `version` is its CLI's, where the page knows it.
#[tauri::command]
pub async fn model_catalog_ask(
    lists: State<'_, ModelCatalogs>,
    place: PlaceForm,
    want: WantForm,
    choice: Option<ModelChoice>,
    version: Option<String>,
) -> Result<AnswerForm, ()> {
    Ok(lists.ask(place, want, choice, version).await)
}
