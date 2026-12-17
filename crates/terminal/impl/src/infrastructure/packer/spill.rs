//! The worker's spill directories: one owner per exact session/generation.
//!
//! The directory is created lazily on the first write, using the ready run
//! path, and remains owned here for as long as its operations or held reads
//! need it. A closed exact pair leaves a marker, so a late write for an old
//! generation never creates its directory again. Closing is idempotent: it
//! stops new work, asks the existing owner to close, waits while reads are
//! held, and retries once after all operations have ended, even with no new
//! event. An error does not mean there are no holds; a remainder that still
//! cannot be closed stays owned and accounted here until instance cleanup,
//! without any I/O on drop.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use keepdeck_vt::record::PreparedSpill;
use keepdeck_vt::{ReadJob, Reserve};

use crate::domain::packing::Sender;
use crate::infrastructure::spill_file::{
    CloseOutcome, Error, Removal, SpillDir, SpillRead, WriteError,
};

pub(super) struct SpillDirs {
    entries: BTreeMap<Sender, Entry>,
}

enum Entry {
    Open(SpillDir),
    Closing(Closing),
    Retained(SpillDir),
    Closed,
}

struct Closing {
    dir: SpillDir,
    idle_retry_used: bool,
}

impl SpillDirs {
    pub(super) fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// Writes `prepared` into `sender`'s directory, creating it on the first
    /// write. A pair already closing, retained or closed never opens again.
    #[allow(dead_code)]
    pub(super) fn write(
        &mut self,
        root: Option<&Path>,
        sender: Sender,
        prepared: &PreparedSpill<'_>,
    ) -> Result<(), WriteError> {
        if let Some(entry) = self.entries.get_mut(&sender) {
            return match entry {
                Entry::Open(dir) => dir.write(prepared),
                Entry::Closing(_) | Entry::Retained(_) | Entry::Closed => {
                    Err(WriteError::Closed)
                }
            };
        }
        let Some(root) = root else {
            return Err(WriteError::Refused(Error::Io(io::Error::new(
                io::ErrorKind::NotConnected,
                "history run is not ready",
            ))));
        };
        let mut dir = match SpillDir::create(root, sender.session.0, sender.generation) {
            Ok(dir) => dir,
            Err(error) => return Err(WriteError::Refused(error)),
        };
        let result = dir.write(prepared);
        self.entries.insert(sender, Entry::Open(dir));
        result
    }

    /// Takes a read task from an open directory. The hold it carries keeps
    /// the owner alive until the operation finishes and [`SpillDirs::operation_done`]
    /// is called.
    #[allow(dead_code)]
    pub(super) fn take_read(&mut self, sender: Sender, job: ReadJob) -> Result<SpillRead, Error> {
        match self.entries.get(&sender) {
            Some(Entry::Open(dir)) => dir.take_read(job),
            _ => Err(not_open()),
        }
    }

    /// Removes one record from an open directory through the same owner.
    #[allow(dead_code)]
    pub(super) fn remove(&mut self, sender: Sender, reserve: Reserve) -> Result<Removal, Error> {
        match self.entries.get_mut(&sender) {
            Some(Entry::Open(dir)) => dir.remove(reserve),
            _ => Err(not_open()),
        }
    }

    /// Tells the registry that one held read for `sender` has ended. A close
    /// waiting on holds retries once the last hold is gone, without waiting
    /// for another event.
    #[allow(dead_code)]
    pub(super) fn operation_done(&mut self, sender: Sender) {
        self.retry_if_idle(sender);
    }

    /// Stops new work for `sender` and closes its directory. A pair that was
    /// never written becomes a closed marker without touching the filesystem.
    pub(super) fn close(&mut self, sender: Sender) {
        match self.entries.get(&sender) {
            None => {
                self.entries.insert(sender, Entry::Closed);
            }
            Some(Entry::Open(_)) => {
                let Some(Entry::Open(mut dir)) = self.entries.remove(&sender) else {
                    unreachable!("the entry was just matched as open")
                };
                let outcome = dir.close();
                self.after_close(sender, dir, outcome);
            }
            Some(Entry::Closing(_)) => self.retry_if_idle(sender),
            Some(Entry::Retained(_)) | Some(Entry::Closed) => {}
        }
    }

    fn after_close(
        &mut self,
        sender: Sender,
        dir: SpillDir,
        outcome: Result<CloseOutcome, Error>,
    ) {
        if matches!(outcome, Ok(CloseOutcome::Closed)) {
            self.entries.insert(sender, Entry::Closed);
            return;
        }
        // An error can still leave held reads behind; only the owner knows
        // whether they are gone, so keep it until operations end.
        if dir.has_holds() {
            self.entries.insert(
                sender,
                Entry::Closing(Closing {
                    dir,
                    idle_retry_used: false,
                }),
            );
            return;
        }
        self.finish_closing(
            sender,
            Closing {
                dir,
                idle_retry_used: false,
            },
        );
    }

    fn retry_if_idle(&mut self, sender: Sender) {
        let Some(Entry::Closing(closing)) = self.entries.get(&sender) else {
            return;
        };
        if closing.idle_retry_used || closing.dir.has_holds() {
            return;
        }
        let Some(Entry::Closing(closing)) = self.entries.remove(&sender) else {
            unreachable!("the entry was just matched as closing")
        };
        self.finish_closing(sender, closing);
    }

    fn finish_closing(&mut self, sender: Sender, mut closing: Closing) {
        if closing.idle_retry_used {
            self.entries.insert(sender, Entry::Retained(closing.dir));
            return;
        }
        closing.idle_retry_used = true;
        match closing.dir.close() {
            Ok(CloseOutcome::Closed) => {
                self.entries.insert(sender, Entry::Closed);
            }
            _ => {
                self.entries.insert(sender, Entry::Retained(closing.dir));
            }
        }
    }
}

fn not_open() -> Error {
    Error::Io(io::Error::new(
        io::ErrorKind::NotConnected,
        "spill session is not open",
    ))
}
