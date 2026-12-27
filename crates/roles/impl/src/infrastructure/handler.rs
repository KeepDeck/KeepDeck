//! The catalog's handler: the only one that touches the world for its
//! machine. Every call to a port runs as blocking work under supervision,
//! and its outcome — a panic included — comes back to the machine as the
//! event of the ask it was for, because the framework recovers nothing.
//! Answers go to whoever awaits them.

use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm_runtime::{supervised, within, Effects, Events};

use super::PendingReplies;
use crate::domain::file::FolderFault;
use crate::domain::machine::{Effect, Event, RoleFolder, Write, WriteStatus};

/// How long the boot read may take before it is counted as not had. Every
/// reader of roles waits for the first catalog, so a folder that does not
/// answer would keep them all waiting. The read is not stopped — blocking
/// work cannot be — but its late answer meets a machine past its boot and
/// changes nothing, and a folder counted unread takes no write this run, so
/// nothing it holds is replaced unseen. A write and its read back have no
/// limit: a write counted failed could still land.
pub const LOAD_LIMIT: Duration = Duration::from_secs(30);

pub struct Handler {
    folder: Arc<dyn RoleFolder>,
    replies: PendingReplies,
}

impl Handler {
    pub fn new(folder: Arc<dyn RoleFolder>, replies: PendingReplies) -> Handler {
        Handler { folder, replies }
    }
}

/// What the folder answered, as the machine reads it: its own failure as
/// what it said, and work that broke or ran past its limit — `none`'s
/// reason, for the log alone — as no answer. Said in the log when it failed.
fn answered<T>(what: &str, answer: Result<Result<T, String>, String>) -> Result<T, FolderFault> {
    match answer {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(detail)) => {
            log::warn!("roles: {what} failed: {detail}");
            Err(FolderFault::Failed { detail })
        }
        Err(none) => {
            log::warn!("roles: {what} gave no answer: {none}");
            Err(FolderFault::NoAnswer)
        }
    }
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            Effect::Answer { request, outcome } => {
                // A caller that stopped waiting — its patience ran out, or it
                // left — hears nothing: what its change came to is said here,
                // so the log holds what the caller was told was not known.
                let late = outcome.clone();
                if !self.replies.complete(request, outcome) {
                    log::warn!("roles: a change was answered after its caller stopped waiting: {late:?}");
                }
            }
            Effect::Load => {
                let folder = Arc::clone(&self.folder);
                events.spawn(async move {
                    let files = within(LOAD_LIMIT, supervised(move || Ok(folder.read()))).await;
                    Some(Event::Loaded { files: answered("the role folder's read", files) })
                });
            }
            Effect::Write { request, write } => {
                let folder = Arc::clone(&self.folder);
                events.spawn(async move {
                    let result = supervised(move || {
                        Ok(match &write {
                            Write::Put { id, content, mode } => folder.put(id, content, *mode),
                            Write::Delete { id } => folder.delete(id).map(|()| WriteStatus::Applied),
                        })
                    })
                    .await;
                    Some(Event::Wrote { request, result: answered("a role file's write", result) })
                });
            }
            Effect::Reread { request } => {
                let folder = Arc::clone(&self.folder);
                events.spawn(async move {
                    let files = supervised(move || Ok(folder.read())).await;
                    Some(Event::Reread { request, files: answered("the role folder's read after a write", files) })
                });
            }
        }
    }
}
