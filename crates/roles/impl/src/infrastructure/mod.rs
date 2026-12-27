//! The role catalog at work: the role folder behind the domain's port, the
//! machine run with its handler and its requester
//! (`keepdeck_fsm_runtime::request`), and the catalog told to the page — what
//! the app's doors hold, as one [`Catalog`].

pub mod folder;
pub mod handler;
pub mod publisher;
pub mod reader;
pub mod sessions;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm_runtime::request::{self, Response};
use keepdeck_fsm_runtime::{At, Runtime};
use serde::Serialize;
use tokio::sync::watch;
use ts_rs::TS;

use crate::domain::role::{Place, Role};
use crate::domain::machine::{update, work, Ask, Caller, ChangeForm, CommandForm, Event, FormFault, Outcome, Preview, Refusal, RequestId, RoleFolder, State};
use folder::RoleDir;
use handler::Handler;
use publisher::{publish, CatalogSink, Told};
pub use reader::Judged;

/// How long a change's caller waits for its answer. A write under way
/// cannot be called back, so the wait ends without it: the caller hears it
/// was not answered — whether it landed shows in the catalog, and asked
/// again it is judged against what landed — while the ask runs to its end.
/// Below the MCP bridge's own wait for the page, with room for the page's
/// [`TOLD_PATIENCE`] after it, so an agent hears this answer and not the
/// bridge's.
pub const ASK_PATIENCE: Duration = Duration::from_secs(20);

/// How long the page waits, once a create is done, for the catalog that
/// holds the new role, so a reader asked next finds it. Said here beside
/// [`ASK_PATIENCE`], so the two are held below the bridge's wait together;
/// the page takes it from the file written beside the exported types.
pub const TOLD_PATIENCE: Duration = Duration::from_secs(5);

/// The running catalog's machine, for the asks it is put and the events it
/// is told.
type Requester = request::Requester<State, Event, RequestId, Outcome>;

/// The callers' answers still awaited, by ask.
pub type PendingReplies = request::PendingReplies<RequestId, Outcome>;

/// What a caller hears of a change it asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Asked {
    /// Written and read back — or, for a removal, nothing stood to remove —
    /// under the id of the role it changed: a new role's is made of its
    /// label, so it is said here.
    Done { id: String },
    Refused { refusal: Refusal },
    /// The catalog was gone before the ask reached it, or the page was told
    /// it stopped: nothing was done.
    NotSent,
    /// The catalog went without answering, or did not answer in time:
    /// whether it was done is not known here.
    Unanswered,
}

/// What a command hears of a role it asked to make: the catalog's answer,
/// or why its arguments made no ask at all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum CommandAsked {
    Asked {
        asked: Asked,
        /// The page waits for this catalog revision or a later one before
        /// returning a create or name collision to its caller.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        revision: Option<u32>,
    },
    BadForm { fault: FormFault },
}

impl CommandAsked {
    /// What a create from a command's arguments comes to with no catalog
    /// this run: its form read all the same — a fault of it is the
    /// arguments', said as ever — and nothing sent.
    pub fn without_catalog(form: CommandForm) -> CommandAsked {
        match form.create() {
            Ok(_) => CommandAsked::Asked { asked: Asked::NotSent, revision: None },
            Err(fault) => CommandAsked::BadForm { fault },
        }
    }
}

impl From<Response<Outcome>> for Asked {
    fn from(response: Response<Outcome>) -> Asked {
        match response {
            Response::Replied(Ok(id)) => Asked::Done { id },
            Response::Replied(Err(refusal)) => Asked::Refused { refusal },
            Response::NotSent => Asked::NotSent,
            Response::Unanswered => Asked::Unanswered,
        }
    }
}

/// The catalog of this run: its machine, reading the folder at once, the
/// states it publishes, and the page it tells.
pub struct Catalog {
    machine: Requester,
    states: watch::Receiver<At<State>>,
    told: Arc<Told>,
}

impl Catalog {
    /// The catalog through `folder`. Call where a tokio runtime is entered.
    pub fn start(folder: Arc<dyn RoleFolder>) -> Catalog {
        let replies = PendingReplies::default();
        let runtime = Runtime::start(State::default(), update, work, Handler::new(folder, replies.clone()));
        let told = Arc::new(Told::default());
        let states = runtime.state();
        tokio::spawn(publish(states.clone(), Arc::clone(&told)));
        Catalog { machine: Requester::new(runtime, replies, RequestId), states, told }
    }

    /// `judgement` of the catalog's roles as they stand: [`reader::judge`].
    pub async fn judge<T>(&self, judgement: impl FnOnce(&[Role]) -> T) -> Judged<T> {
        reader::judge(self.states.clone(), judgement).await
    }

    /// What a create under `label` at `place` would come to, as the folder
    /// stands: [`reader::preview`].
    pub async fn preview(&self, label: &str, place: &Place) -> Judged<Preview> {
        reader::preview(self.states.clone(), label, place).await
    }

    /// [`Catalog::start`] on the role folder at `root`.
    pub fn start_at(root: &Path) -> Catalog {
        Catalog::start(Arc::new(RoleDir::new(root)))
    }

    /// The page from now on: told the catalog as it stands, and every change
    /// of it.
    pub fn subscribe(&self, page: Arc<dyn CatalogSink>) {
        self.told.subscribe(page);
    }

    /// `change`, as it was typed, asked of the folder by `caller`: answered
    /// once it is written and read back, or refused — not sent once the
    /// page is told the catalog no more, and not answered past
    /// [`ASK_PATIENCE`].
    pub async fn ask(&self, caller: Caller, change: ChangeForm) -> Asked {
        if self.told.stopped() {
            return Asked::NotSent;
        }
        let change = change.into();
        let answer = self.machine.request(|request| Event::Asked(Ask { request, caller, change }));
        tokio::time::timeout(ASK_PATIENCE, answer).await.map_or(Asked::Unanswered, Asked::from)
    }

    /// A role made as a command's arguments say it, asked by `caller`: its
    /// form read first, and a fault of it answered before anything is
    /// asked — then [`Catalog::ask`].
    pub async fn create(&self, caller: Caller, form: CommandForm) -> CommandAsked {
        match form.create() {
            Ok(change) => {
                let asked = self.ask(caller, change).await;
                // The runtime publishes state before running the answer effect.
                // A later refresh here also covers the one the caller needs.
                let revision = match asked {
                    Asked::Done { .. } | Asked::Refused { refusal: Refusal::Taken } => Some(self.states.borrow().value.revision),
                    _ => None,
                };
                CommandAsked::Asked { asked, revision }
            }
            Err(fault) => CommandAsked::BadForm { fault },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, CommandAsked, CommandForm, FormFault, TOLD_PATIENCE};

    fn form(implements: Option<&str>, standing: Option<&str>) -> CommandForm {
        CommandForm { label: "Docs".into(), summary: "writes".into(), core: None, charter: "You WRITE.".into(), implements: implements.map(str::to_string), standing: standing.map(str::to_string), repeatable: None, grants: None }
    }

    #[test]
    fn with_no_catalog_a_command_s_form_fault_is_still_said_and_nothing_is_sent() {
        assert_eq!(CommandAsked::without_catalog(form(Some("reviewer"), Some("peer"))), CommandAsked::BadForm { fault: FormFault::BothPlaces });
        assert_eq!(CommandAsked::without_catalog(form(None, None)), CommandAsked::Asked { asked: Asked::NotSent, revision: None });
    }

    /// The page's wait for a told catalog, as the page reads it — written
    /// here, so the number is said once.
    #[test]
    fn the_page_s_patience_is_written_beside_the_exported_types() {
        let text = format!(
            "// Written by the roles crate's test `the_page_s_patience_is_written_beside_the_exported_types`. Do not edit.\n\n/** How long the page waits, once a create is done, for the catalog that holds the new role, in milliseconds. */\nexport const TOLD_PATIENCE_MS = {};\n",
            TOLD_PATIENCE.as_millis()
        );
        let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("roles");
        let path = dir.join("patience.ts");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::create_dir_all(&dir).expect("the folder");
            std::fs::write(&path, text).expect("written");
        }
    }
}
