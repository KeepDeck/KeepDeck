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
//!
//! After each operation the pair it touched publishes what its files take
//! ([`Published`]), whether open, closing or retained, from its directory's
//! counts: no other pair and no file is looked at. A pair with no file left
//! has no row.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::Arc;

use keepdeck_vt::record::{self, PreparedSpill};
use keepdeck_vt::{ReadJob, Reserve};

use super::usage::{Published, Row};
use crate::domain::packing::Sender;
use crate::infrastructure::spill_file::{
    CloseOutcome, Error, Quota, Removal, SpillDir, SpillRead, WriteError,
};

pub(super) struct SpillDirs {
    entries: BTreeMap<Sender, Entry>,
    /// Removal bookkeeping scoped to each still-open pair and cleared when
    /// that pair closes.
    removals: BTreeMap<Sender, Removals>,
    /// One accounting owner for the whole application instance.
    quota: Arc<Quota>,
    /// What each pair's files take, for readers off this thread.
    published: Arc<Published>,
}

#[derive(Default)]
struct Removals {
    /// Full Reserves whose removal was requested and awaits confirmation.
    pending: BTreeSet<(u64, u64, u64)>,
    /// Successful removals whose one expected repeat may still arrive.
    confirmed: BTreeSet<(u64, u64, u64)>,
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
        Self::with_quota(Arc::new(Quota::default()))
    }

    pub(super) fn with_quota(quota: Arc<Quota>) -> Self {
        Self {
            entries: BTreeMap::new(),
            removals: BTreeMap::new(),
            quota,
            published: Arc::default(),
        }
    }

    /// Where what each pair's files take is published.
    pub(super) fn published(&self) -> Arc<Published> {
        Arc::clone(&self.published)
    }

    /// `sender`'s row published as its directory counts it now.
    fn publish(&self, sender: Sender) {
        let dir = match self.entries.get(&sender) {
            Some(Entry::Open(dir)) => Some((false, false, dir)),
            Some(Entry::Closing(closing)) => Some((true, false, &closing.dir)),
            Some(Entry::Retained(dir)) => Some((true, true, dir)),
            Some(Entry::Closed) | None => None,
        };
        let row = dir
            .map(|(leaving, retained, dir)| Row {
                leaving,
                retained,
                usage: dir.usage(),
            })
            .filter(|row| row.usage.files > 0);
        self.published.set(sender, row);
    }

    /// How many bytes the files of every directory take on the disk, as the
    /// quota counts them.
    pub(super) fn used_bytes(&self) -> u64 {
        self.quota.used_bytes()
    }

    /// Writes `prepared` into `sender`'s directory, creating it on the first
    /// write. A pair already closing, retained or closed never opens again.
    /// A leftover whose cleanup failed is already registered by the owner
    /// with its actual bytes (including zero); this worker also initiates
    /// its removal immediately instead of waiting for a separate request.
    #[allow(dead_code)]
    pub(super) fn write(
        &mut self,
        root: Option<&Path>,
        sender: Sender,
        prepared: &PreparedSpill<'_>,
    ) -> Result<(), WriteError> {
        let result = self.write_record(root, sender, prepared);
        self.publish(sender);
        result
    }

    fn write_record(
        &mut self,
        root: Option<&Path>,
        sender: Sender,
        prepared: &PreparedSpill<'_>,
    ) -> Result<(), WriteError> {
        let reserve = prepared.reserve();
        self.clear_removal(sender, reserve);
        if self.entries.contains_key(&sender) {
            let result = match self.entries.get_mut(&sender) {
                Some(Entry::Open(dir)) => dir.write(prepared),
                Some(Entry::Closing(_)) | Some(Entry::Retained(_)) | Some(Entry::Closed) => {
                    Err(WriteError::Closed)
                }
                None => unreachable!("the entry was just checked as present"),
            };
            return self.after_write(sender, reserve, result);
        }
        let Some(root) = root else {
            return Err(WriteError::Refused(not_open()));
        };
        let mut dir = match SpillDir::create_with_quota(
            root,
            sender.session.0,
            sender.generation,
            Arc::clone(&self.quota),
        ) {
            Ok(dir) => dir,
            Err(error) => return Err(WriteError::Refused(error)),
        };
        let result = dir.write(prepared);
        self.entries.insert(sender, Entry::Open(dir));
        self.after_write(sender, reserve, result)
    }

    fn after_write(
        &mut self,
        sender: Sender,
        reserve: Reserve,
        result: Result<(), WriteError>,
    ) -> Result<(), WriteError> {
        match result {
            Ok(()) => {
                self.clear_removal(sender, reserve);
                Ok(())
            }
            Err(WriteError::Leftover {
                write,
                cleanup,
                bytes,
            }) => {
                // The owner registered the actual bytes before returning
                // Leftover, including when zero bytes reached the file.
                self.clear_removal(sender, reserve);
                let _ = self.remove_record(sender, reserve, true);
                Err(WriteError::Leftover {
                    write,
                    cleanup,
                    bytes,
                })
            }
            other => other,
        }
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
    /// A direct successful removal leaves no confirmation marker; only a
    /// single expected repeat from a special removal path is redeemed here,
    /// once, by the full Reserve. An unknown or foreign record still reports
    /// `WrongRecord`.
    #[allow(dead_code)]
    pub(super) fn remove(&mut self, sender: Sender, reserve: Reserve) -> Result<Removal, Error> {
        let result = self.remove_record(sender, reserve, false);
        self.publish(sender);
        result
    }

    /// Performs one removal; `expect_repeat` is true only for a deletion the
    /// worker itself initiated (a Leftover cleanup), whose one repeat may
    /// consume a confirmation. Direct removals do not retain confirmation.
    fn remove_record(
        &mut self,
        sender: Sender,
        reserve: Reserve,
        expect_repeat: bool,
    ) -> Result<Removal, Error> {
        let key = reserve_key(reserve);
        if let Some(state) = self.removals.get_mut(&sender) {
            if state.confirmed.remove(&key) {
                return Ok(Removal::Removed);
            }
        }
        let result = match self.entries.get_mut(&sender) {
            Some(Entry::Open(dir)) => dir.remove(reserve),
            _ => Err(not_open()),
        };
        match result {
            Ok(Removal::Removed) => {
                let state = self.removals.entry(sender).or_default();
                state.pending.remove(&key);
                if expect_repeat {
                    state.confirmed.insert(key);
                } else {
                    state.confirmed.remove(&key);
                }
                Ok(Removal::Removed)
            }
            Ok(Removal::Deferred) => {
                self.removals.entry(sender).or_default().pending.insert(key);
                Ok(Removal::Deferred)
            }
            Ok(Removal::NotRequested) => Ok(Removal::NotRequested),
            Err(Error::Record(record::Error::WrongRecord)) => {
                if self
                    .removals
                    .get_mut(&sender)
                    .is_some_and(|state| state.pending.remove(&key))
                {
                    Ok(Removal::Removed)
                } else {
                    Err(Error::Record(record::Error::WrongRecord))
                }
            }
            Err(error) => Err(error),
        }
    }

    /// Tells the registry that one held read for `sender` has ended and
    /// carries its full-Reserve removal outcome. Confirming a pending
    /// removal clears pending and keeps only its one expected repeat; a close
    /// waiting on holds retries once the last hold is gone, without waiting
    /// for another event.
    #[allow(dead_code)]
    pub(super) fn operation_done(
        &mut self,
        sender: Sender,
        reserve: Reserve,
        removal: &Result<Removal, Error>,
    ) {
        let key = reserve_key(reserve);
        if let Some(state) = self.removals.get_mut(&sender) {
            if matches!(removal, Ok(Removal::Removed)) && state.pending.remove(&key) {
                state.confirmed.insert(key);
            } else if !state.pending.contains(&key) {
                // This operation for the same full Reserve finished without
                // an unredeemed repeat; expire its stale confirmation here.
                state.confirmed.remove(&key);
            }
        }
        self.retry_if_idle(sender);
        // A removal the read left to its end may have come now.
        self.publish(sender);
    }

    /// Stops new work for `sender` and closes its directory. Removal
    /// confirmations belong to the pair and are cleared here. A pair that
    /// was never written becomes a closed marker without touching the
    /// filesystem.
    pub(super) fn close(&mut self, sender: Sender) {
        self.removals.remove(&sender);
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
        self.publish(sender);
    }

    /// Tries once more to remove what this instance's histories left behind:
    /// each open pair's failed writes' leftovers, and every closing or
    /// retained pair's remaining files, which close again. Records of open
    /// pairs that are still to go stay with their feeder, which asks again
    /// itself. A leftover removed here keeps its one expected repeat, so a
    /// late removal of it still hears it removed. Each pair touched publishes
    /// what remains after.
    pub(super) fn retry(&mut self) {
        let senders: Vec<Sender> = self
            .entries
            .iter()
            .filter(|(_, entry)| !matches!(entry, Entry::Closed))
            .map(|(sender, _)| *sender)
            .collect();
        for sender in senders {
            match self.entries.get(&sender) {
                Some(Entry::Open(dir)) => {
                    for reserve in dir.leftovers() {
                        let _ = self.remove_record(sender, reserve, true);
                    }
                }
                // A read ends within one worker job, so a closing pair
                // still held here is one whose own retry is yet to come.
                Some(Entry::Closing(closing)) if closing.dir.has_holds() => continue,
                Some(Entry::Closing(_)) | Some(Entry::Retained(_)) => {
                    let dir = match self.entries.remove(&sender) {
                        Some(Entry::Closing(closing)) => closing.dir,
                        Some(Entry::Retained(dir)) => dir,
                        _ => unreachable!("the entry was just matched as closing or retained"),
                    };
                    self.close_again(sender, dir);
                }
                Some(Entry::Closed) | None => continue,
            }
            self.publish(sender);
        }
    }

    /// Closes `dir` once more: closed when nothing is left, else retained.
    fn close_again(&mut self, sender: Sender, mut dir: SpillDir) {
        let entry = match dir.close() {
            Ok(CloseOutcome::Closed) => Entry::Closed,
            _ => Entry::Retained(dir),
        };
        self.entries.insert(sender, entry);
    }

    fn clear_removal(&mut self, sender: Sender, reserve: Reserve) {
        let key = reserve_key(reserve);
        if let Some(state) = self.removals.get_mut(&sender) {
            state.pending.remove(&key);
            state.confirmed.remove(&key);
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

fn reserve_key(reserve: Reserve) -> (u64, u64, u64) {
    (reserve.session, reserve.generation, reserve.id)
}

fn not_open() -> Error {
    Error::Io(io::Error::new(
        io::ErrorKind::NotConnected,
        "spill session is not open",
    ))
}
