//! The role catalog's machine: the one owner of the role folder. It reads the
//! folder before anything is written, and takes the asks to change it one at
//! a time.
//!
//! Three rules it holds:
//!
//! - NOTHING IS WRITTEN FROM A STATE THAT WAS NOT READ. An ask waits for the
//!   folder's read; a folder that could not be read refuses every ask, since
//!   a write then could replace a file nobody saw.
//! - ONE WRITE AT A TIME, judged at the head. An ask only joins the queue;
//!   the head is judged against the files as they stand once every write
//!   before it is done and read back — so two creates of one id cannot both
//!   pass. Who asks is judged there too: the person changes anything, an
//!   agent only creates, within what its own role grants.
//! - A WRITE IS ANSWERED ONCE IT IS READ BACK. A read back that fails leaves
//!   the files as last read with the write applied, and says so; the write
//!   landed, and is not reported as failed. A name collision also refreshes
//!   the folder, but the refused write never applies.

mod judge;
mod port;
#[cfg(test)]
mod tests;
mod wire;

use std::collections::{BTreeMap, VecDeque};

use keepdeck_fsm::{stay, to, Next, Owed};

use super::catalog::{merge, Catalog, Problem};
use super::file::{read_entry, Entry, FolderFault, RoleFile};
use super::role::{Grants, RoleTexts, Shape};
use super::roster::Seat;

pub use judge::{Refusal, Write};
pub use port::{PutMode, RoleFolder, WriteStatus};
pub use wire::{ChangeForm, CommandForm, FormFault, Preview, RoleCatalog};

/// A caller's ask, by the id its requester minted: what an answer names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(pub u64);

/// A change asked of the role files. An edit's id is taken as a typed
/// address is — trimmed, and in lowercase; a removal's as its file's name
/// is spelled; a new role's is made of its label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A role of the user's own, under the id its label makes — one
    /// nothing holds yet.
    Create { texts: RoleTexts, shape: Shape },
    /// New texts for a role the catalog has — a built-in's, which keeps what
    /// it is, or one of the user's own, which takes `grants` too, or keeps
    /// its own when there are none. Where a role seats its holders is fixed
    /// when it is made: an edit never moves an address.
    Edit { id: String, texts: RoleTexts, grants: Option<Grants> },
    /// The file of `id` gone, as its name is spelled — the space around it
    /// aside: a role of the user's own removed, a built-in back to its
    /// shipped texts, a file that briefs nobody cleared away. A file under
    /// another spelling alone is refused, as an edit is; with no file of
    /// that name there at all, it is done.
    Remove { id: String },
}

/// What an ask came to: done under the id of the role it changed — a new
/// role's is the catalog's to make, so its asker hears it here — or why not.
pub type Outcome = Result<String, Refusal>;

/// The role folder, as the machine knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Folder {
    /// Not read yet: asks wait.
    Unread,
    Known {
        /// Every file, by the id its name carries.
        entries: BTreeMap<String, Entry>,
        /// The last refresh failed. Only successful writes have been
        /// applied to the previous entries.
        reread_failed: bool,
    },
    /// The read at boot failed, and why: the built-ins stand alone, and
    /// nothing is written.
    Unreadable { fault: FolderFault },
}

/// Who asks a change — said by every ask, so no door can leave it out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The person, in Settings: any change, with any grants.
    Person,
    /// An agent: by its seat — what the role on it grants is the catalog's
    /// to say, read at the head of the queue through the one function that
    /// says a seat's role, and a seat with no role grants nothing — and the
    /// seats the deck's panes hold, whose roles it may not make again.
    Agent { seat: Seat, held: Vec<Seat> },
}

/// One ask in the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub request: RequestId,
    pub caller: Caller,
    pub change: Change,
}

/// The ask at the head that passed, while its write is under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Writing {
    pub request: RequestId,
    pub write: Write,
    /// Once the folder reports a write or collision, the next step is a reread.
    pub status: Option<WriteStatus>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub folder: Folder,
    /// Counts completed refreshes in this run, even when the roles return
    /// to the same contents between snapshots.
    pub revision: u32,
    /// Asks not judged yet, oldest first.
    pub waiting: VecDeque<Ask>,
    pub writing: Option<Writing>,
}

impl Default for State {
    fn default() -> State {
        State { folder: Folder::Unread, revision: 0, waiting: VecDeque::new(), writing: None }
    }
}

impl State {
    /// The catalog as the machine knows it: none before the folder is read,
    /// and the built-ins alone when it could not be — said among its
    /// problems, as a read back that failed is.
    pub fn catalog(&self) -> Option<Catalog> {
        let (mut catalog, said) = match &self.folder {
            Folder::Unread => return None,
            Folder::Known { entries, reread_failed, .. } => (merge(entries), reread_failed.then_some(Problem::NotReadBack)),
            Folder::Unreadable { fault } => (merge(&BTreeMap::new()), Some(Problem::FolderUnreadable { fault: fault.clone() })),
        };
        catalog.problems.extend(said);
        Some(catalog)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The folder's read at boot.
    Loaded { files: Result<Vec<RoleFile>, FolderFault> },
    Asked(Ask),
    /// The folder's answer to the write of `request`.
    Wrote { request: RequestId, result: Result<WriteStatus, FolderFault> },
    /// The folder read back after the write of `request`.
    Reread { request: RequestId, files: Result<Vec<RoleFile>, FolderFault> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Read the folder.
    Load,
    Write { request: RequestId, write: Write },
    /// Read the folder back after the write of `request`.
    Reread { request: RequestId },
    Answer { request: RequestId, outcome: Outcome },
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    match event {
        Event::Loaded { files } => {
            if next.folder != Folder::Unread {
                return stay();
            }
            next.folder = match files {
                Ok(files) => Folder::Known { entries: entries_of(files), reread_failed: false },
                Err(fault) => Folder::Unreadable { fault },
            };
        }
        Event::Asked(ask) => next.waiting.push_back(ask),
        Event::Wrote { request, result } => {
            let Some(writing) = next.writing.as_mut().filter(|writing| writing.request == request && writing.status.is_none()) else {
                return stay();
            };
            match result {
                Ok(status) => writing.status = Some(status),
                Err(fault) => {
                    next.writing = None;
                    effects.push(Effect::Answer { request, outcome: Err(Refusal::WriteFailed { fault }) });
                }
            }
        }
        Event::Reread { request, files } => {
            let Some(Writing { write, status: Some(status), .. }) = state.writing.as_ref().filter(|writing| writing.request == request) else {
                return stay();
            };
            let outcome = match status {
                WriteStatus::Applied => Ok(write.id().to_string()),
                WriteStatus::AlreadyExists => Err(Refusal::Taken),
            };
            if let Folder::Known { entries, reread_failed, .. } = &mut next.folder {
                match files {
                    Ok(files) => {
                        *entries = entries_of(files);
                        *reread_failed = false;
                    }
                    Err(_) => {
                        if outcome.is_ok() {
                            write.apply(entries);
                        }
                        *reread_failed = true;
                    }
                }
            }
            next.revision += 1;
            next.writing = None;
            effects.push(Effect::Answer { request, outcome });
        }
    }
    judge::advance(&mut next, &mut effects);
    effects.into_iter().fold(to(next), Next::run)
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    if state.folder == Folder::Unread {
        return Owed::nothing().run(Effect::Load);
    }
    match &state.writing {
        None => Owed::nothing(),
        Some(writing) if writing.status.is_none() => Owed::nothing().run(Effect::Write { request: writing.request, write: writing.write.clone() }),
        Some(writing) => Owed::nothing().run(Effect::Reread { request: writing.request }),
    }
}

fn entries_of(files: Vec<RoleFile>) -> BTreeMap<String, Entry> {
    files.into_iter().map(|file| (file.id, read_entry(&file.bytes))).collect()
}
