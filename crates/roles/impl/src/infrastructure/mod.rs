//! The role catalog at work: the role folder and the briefed fingerprint
//! behind the domain's ports, the machine run with its handler and its
//! requester (`keepdeck_fsm_runtime::request`), and the catalog told to the
//! page — what the app's doors hold, as one [`Catalog`].

pub mod briefed;
pub mod folder;
pub mod handler;
pub mod publisher;

use std::path::Path;
use std::sync::Arc;

use keepdeck_fsm_runtime::request::{self, Response};
use keepdeck_fsm_runtime::Runtime;
use serde::Serialize;
use ts_rs::TS;

use crate::domain::catalog::Fingerprint;
use crate::domain::machine::{update, work, Ask, BriefedStore, Caller, ChangeForm, Event, Outcome, Refusal, RequestId, RoleFolder, State};
use briefed::{BriefedFile, BRIEFED_FILE};
use folder::RoleDir;
use handler::Handler;
use publisher::{publish, CatalogSink, Told};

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
    /// Written and read back.
    Done,
    Refused { refusal: Refusal },
    /// The catalog was gone before the ask reached it: nothing was done.
    NotSent,
    /// The catalog went without answering.
    Unanswered,
}

impl From<Response<Outcome>> for Asked {
    fn from(response: Response<Outcome>) -> Asked {
        match response {
            Response::Replied(Ok(())) => Asked::Done,
            Response::Replied(Err(refusal)) => Asked::Refused { refusal },
            Response::NotSent => Asked::NotSent,
            Response::Unanswered => Asked::Unanswered,
        }
    }
}

/// The catalog of this run: its machine, reading the folder at once, and
/// the page it tells.
pub struct Catalog {
    machine: Requester,
    told: Arc<Told>,
}

impl Catalog {
    /// The catalog through `folder` and `briefed`. Call where a tokio
    /// runtime is entered.
    pub fn start(folder: Arc<dyn RoleFolder>, briefed: Arc<dyn BriefedStore>) -> Catalog {
        let replies = PendingReplies::default();
        let runtime = Runtime::start(State::default(), update, work, Handler::new(folder, briefed, replies.clone()));
        let told = Arc::new(Told::default());
        tokio::spawn(publish(runtime.state(), Arc::clone(&told)));
        Catalog { machine: Requester::new(runtime, replies, RequestId), told }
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
