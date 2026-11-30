//! The catalog's handler: the only one that touches the world for its
//! machine. Every call to a port runs as blocking work under supervision,
//! and its outcome — a panic included — comes back to the machine as the
//! event of the ask it was for, because the framework recovers nothing.
//! Answers go to whoever awaits them.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use keepdeck_fsm_runtime::{supervised, Effects, Events};

use super::PendingReplies;
use crate::domain::file::FolderFault;
use crate::domain::machine::{BriefedStore, Effect, Event, RoleFolder, Write};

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
    briefed: Arc<dyn BriefedStore>,
    replies: PendingReplies,
    saves: Arc<Latest>,
    /// The saves asked for so far — each one's number in [`Latest`].
    saves_asked: u64,
}

impl Handler {
    pub fn new(folder: Arc<dyn RoleFolder>, briefed: Arc<dyn BriefedStore>, replies: PendingReplies) -> Handler {
        Handler { folder, briefed, replies, saves: Arc::default(), saves_asked: 0 }
    }
}

/// Writes that land latest-asked-last. Each runs as blocking work of its
/// own, and two of them start in no set order: unordered, a save asked
/// earlier could land after a later one and store a fingerprint the teams
/// were briefed past.
#[derive(Default)]
struct Latest {
    /// The number of the last write that ran.
    ran: Mutex<u64>,
}

impl Latest {
    /// Run `write`, numbered `asked`, unless a later one ran already; one at
    /// a time.
    fn run(&self, asked: u64, write: impl FnOnce()) {
        let mut ran = self.ran.lock().unwrap_or_else(PoisonError::into_inner);
        if asked > *ran {
            write();
            *ran = asked;
        }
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
            // A caller that stopped waiting is no one to tell.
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
                let (folder, briefed) = (Arc::clone(&self.folder), Arc::clone(&self.briefed));
                events.spawn(async move {
                    let read = tokio::time::timeout(LOAD_LIMIT, supervised(move || Ok((folder.read(), briefed.load()))));
                    let read = read.await.unwrap_or_else(|_| Err(format!("not done within {} s", LOAD_LIMIT.as_secs())));
                    let (files, briefed) = match read {
                        Ok((files, briefed)) => (Ok(files), briefed),
                        Err(none) => (Err(none), None),
                    };
                    Some(Event::Loaded { files: answered("the role folder's read", files), briefed })
                });
            }
            Effect::Write { request, write } => {
                let folder = Arc::clone(&self.folder);
                events.spawn(async move {
                    let result = supervised(move || {
                        Ok(match &write {
                            Write::Put { id, content } => folder.put(id, content),
                            Write::Delete { id } => folder.delete(id),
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
            // A fingerprint that did not land costs one brief at the next
            // launch, missed or sent twice; nothing waits on it.
            Effect::SaveBriefed { fingerprint } => {
                self.saves_asked += 1;
                let (briefed, saves, asked) = (Arc::clone(&self.briefed), Arc::clone(&self.saves), self.saves_asked);
                events.spawn(async move {
                    let saved = supervised(move || {
                        let mut saved = Ok(());
                        saves.run(asked, || saved = briefed.save(&fingerprint));
                        Ok(saved)
                    });
                    let _ = answered("the briefed fingerprint's save", saved.await);
                    None
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_asked_earlier_does_not_run_after_a_later_one() {
        let latest = Latest::default();
        let ran = Mutex::new(Vec::new());
        latest.run(2, || ran.lock().unwrap().push(2));
        latest.run(1, || ran.lock().unwrap().push(1));
        latest.run(3, || ran.lock().unwrap().push(3));
        assert_eq!(*ran.lock().unwrap(), [2, 3]);
    }
}
