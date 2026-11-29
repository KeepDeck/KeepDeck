//! The role catalog at work: the role folder and the briefed fingerprint
//! behind the domain's ports, and the machine run with its handler and its
//! requester (`keepdeck_fsm_runtime::request`) — the machine names each
//! ask, and answers it by an effect the handler hands on.

pub mod briefed;
pub mod folder;
pub mod handler;

use std::path::Path;
use std::sync::Arc;

use keepdeck_fsm_runtime::{request, Runtime};

use crate::domain::machine::{update, work, BriefedStore, Event, Outcome, RequestId, RoleFolder, State};
use briefed::{BriefedFile, BRIEFED_FILE};
use folder::RoleDir;
use handler::Handler;

/// The running catalog, for the asks it is put and the events it is told.
pub type Requester = request::Requester<State, Event, RequestId, Outcome>;

/// The callers' answers still awaited, by ask.
pub type PendingReplies = request::PendingReplies<RequestId, Outcome>;

/// The catalog's machine at work through `folder` and `briefed`, reading the
/// folder at once.
pub fn start(folder: Arc<dyn RoleFolder>, briefed: Arc<dyn BriefedStore>) -> Requester {
    let replies = PendingReplies::default();
    let machine = Runtime::start(State::default(), update, work, Handler::new(folder, briefed, replies.clone()));
    Requester::new(machine, replies, RequestId)
}

/// [`start`] on the role folder at `root`, with the fingerprint in it.
pub fn start_at(root: &Path) -> Requester {
    start(Arc::new(RoleDir::new(root)), Arc::new(BriefedFile::new(root.join(BRIEFED_FILE))))
}
