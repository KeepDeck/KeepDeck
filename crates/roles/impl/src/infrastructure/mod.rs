//! The role catalog at work: the role folder and the briefed fingerprint
//! behind the domain's ports, the machine run with its handler and its
//! requester (`keepdeck_fsm_runtime::request`), and the catalog told to the
//! page — what the app's doors hold, as one [`Catalog`].

pub mod briefed;
pub mod folder;
pub mod handler;
pub mod publisher;
pub mod reader;

use std::path::Path;
use std::sync::Arc;

use keepdeck_fsm_runtime::request::{self, Response};
use keepdeck_fsm_runtime::{At, Runtime};
use serde::Serialize;
use tokio::sync::watch;
use ts_rs::TS;

use crate::domain::catalog::Fingerprint;
use crate::domain::role::{Place, Role};
use crate::domain::machine::{update, work, Ask, BriefedStore, Caller, ChangeForm, Event, Outcome, Preview, Refusal, RequestId, RoleFolder, State};
use briefed::{BriefedFile, BRIEFED_FILE};
use folder::RoleDir;
use handler::Handler;
use publisher::{publish, CatalogSink, Told};
pub use reader::Judged;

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
    /// The catalog was gone before the ask reached it: nothing was done.
    NotSent,
    /// The catalog went without answering.
    Unanswered,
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
    /// The catalog through `folder` and `briefed`. Call where a tokio
    /// runtime is entered.
    pub fn start(folder: Arc<dyn RoleFolder>, briefed: Arc<dyn BriefedStore>) -> Catalog {
        let replies = PendingReplies::default();
        let runtime = Runtime::start(State::default(), update, work, Handler::new(folder, briefed, replies.clone()));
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

    /// [`Catalog::start`] on the role folder at `root`, with the fingerprint
    /// in it.
    pub fn start_at(root: &Path) -> Catalog {
        Catalog::start(Arc::new(RoleDir::new(root)), Arc::new(BriefedFile::new(root.join(BRIEFED_FILE))))
    }

    /// The page from now on: told the catalog as it stands, and every change
    /// of it.
    pub fn subscribe(&self, page: Arc<dyn CatalogSink>) {
        self.told.subscribe(page);
    }

    /// `change`, as it was typed, asked of the folder by `caller`: answered
    /// once it is written and read back, or refused.
    pub async fn ask(&self, caller: Caller, change: ChangeForm) -> Asked {
        let change = change.into();
        self.machine.request(|request| Event::Asked(Ask { request, caller, change })).await.into()
    }

    /// A brief with the catalog of `fingerprint` reached someone. False for
    /// text that is no fingerprint, or a catalog gone.
    pub fn rebriefed(&self, fingerprint: &str) -> bool {
        Fingerprint::parse(fingerprint).is_some_and(|fingerprint| self.machine.send(Event::Rebriefed { fingerprint }))
    }
}
