//! The worker's spill directories: one owner per exact session/generation.
//!
//! The directory is created lazily on the first write, using the ready run
//! path, and remains owned here for as long as its operations or held reads
//! need it. A pair is kept here only from its opening until nothing of it is
//! left on the disk, and only one kept, and not closed, may write: a late write
//! for an old generation finds none and never creates its directory again. When
//! a closing is tried again, and when what is left is let be, the domain says
//! ([`history_dir`]); a remainder that still cannot be closed stays owned and
//! accounted here until instance cleanup, without any I/O on drop.
//!
//! After each operation the pair it touched publishes what its files take
//! ([`Published`]), whether open, closing or retained, from its directory's
//! counts: no other pair and no file is looked at. A pair with no file left
//! has no row.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::Arc;

use keepdeck_fsm::Work;
use keepdeck_vt::record::{self, PreparedSpill};
use keepdeck_vt::{ReadJob, Reserve};

use super::usage::{Published, Row};
use crate::domain::history_dir::{self, Effect, Event, Outcome, Phase};
use crate::domain::packing::Sender;
use crate::infrastructure::spill_file::{
    CloseOutcome, Error, Quota, Removal, SpillDir, SpillRead, WriteError,
};

pub(super) struct SpillDirs {
    pairs: BTreeMap<Sender, Pair>,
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
    /// Removals that waited for a read and came as it ended, whose one
    /// expected repeat may still arrive: the terminal sends it once the
    /// read's result tells it of them. Nothing else is repeated.
    confirmed: BTreeSet<(u64, u64, u64)>,
}

/// One pair kept: where it stands, and its directory once a write made it.
struct Pair {
    phase: Phase,
    dir: Option<SpillDir>,
}

impl Pair {
    /// Whether reads still hold records of its directory.
    fn held(&self) -> bool {
        self.dir.as_ref().is_some_and(SpillDir::has_holds)
    }

    /// Its directory closed, and what came of it. With none made, no file is
    /// looked at.
    fn close_dir(&mut self) -> Option<Outcome> {
        let Some(dir) = &mut self.dir else {
            return Some(Outcome::Gone);
        };
        match dir.close_batch() {
            Ok(None) => None,
            Ok(Some(CloseOutcome::Closed)) => Some(Outcome::Gone),
            // An error can still leave held reads behind; only the owner knows
            // whether they are gone.
            Ok(Some(CloseOutcome::Held)) | Err(_) => Some(Outcome::Left { held: self.held() }),
        }
    }
}

impl SpillDirs {
    pub(super) fn new() -> Self {
        Self::with_quota(Arc::new(Quota::default()))
    }

    pub(super) fn with_quota(quota: Arc<Quota>) -> Self {
        Self {
            pairs: BTreeMap::new(),
            removals: BTreeMap::new(),
            quota,
            published: Arc::default(),
        }
    }

    /// The quota every directory is under.
    pub(super) fn quota(&self) -> Arc<Quota> {
        Arc::clone(&self.quota)
    }

    /// Where what each pair's files take is published.
    pub(super) fn published(&self) -> Arc<Published> {
        Arc::clone(&self.published)
    }

    /// `sender`'s row published as its directory counts it now.
    fn publish(&self, sender: Sender) {
        let row = self
            .pairs
            .get(&sender)
            .and_then(|pair| {
                Some(Row {
                    leaving: pair.phase != Phase::Live,
                    retained: pair.phase == Phase::Retained,
                    usage: pair.dir.as_ref()?.usage(),
                })
            })
            .filter(|row| row.usage.files > 0);
        self.published.set(sender, row);
    }

    /// How many bytes the files of every directory take on the disk, as the
    /// quota counts them.
    pub(super) fn used_bytes(&self) -> u64 {
        self.quota.used_bytes()
    }

    /// `sender`'s terminal opens: its writes are taken from now on. Told once,
    /// before any work of its. Its directory waits for the first write.
    pub(super) fn open(&mut self, sender: Sender) {
        self.update(sender, Event::Opened);
    }

    /// Whether `sender`'s terminal is open still: only then are its writes
    /// taken.
    pub(super) fn is_open(&self, sender: Sender) -> bool {
        let pair = self.pairs.get(&sender);
        pair.is_some_and(|pair| pair.phase == Phase::Live)
    }

    /// Writes `prepared` into `sender`'s directory, creating it on the first
    /// write. A pair not open, or closed since, is refused before the run path
    /// is looked at.
    /// A leftover whose cleanup failed is already registered by the owner
    /// with its actual bytes (including zero); this worker also initiates
    /// its removal immediately instead of waiting for a separate request.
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
        let Some(Pair {
            phase: Phase::Live,
            dir: kept,
        }) = self.pairs.get_mut(&sender)
        else {
            return self.after_write(sender, reserve, Err(WriteError::Closed));
        };
        if let Some(dir) = kept {
            let result = dir.write(prepared);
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
        *kept = Some(dir);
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
                // Its terminal knows no record of it and asks for nothing.
                self.clear_removal(sender, reserve);
                let _ = self.remove_record(sender, reserve);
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
    pub(super) fn take_read(&mut self, sender: Sender, job: ReadJob) -> Result<SpillRead, Error> {
        match self.pairs.get(&sender) {
            Some(Pair {
                phase: Phase::Live,
                dir: Some(dir),
            }) => dir.take_read(job),
            _ => Err(not_open()),
        }
    }

    /// Removes one record from an open directory through the same owner.
    /// Only the single expected repeat of a removal that waited for a read
    /// ([`SpillDirs::operation_done`]) is redeemed here, once, by the full
    /// Reserve. An unknown or foreign record still reports `WrongRecord`.
    pub(super) fn remove(&mut self, sender: Sender, reserve: Reserve) -> Result<Removal, Error> {
        let result = self.remove_record(sender, reserve);
        self.publish(sender);
        result
    }

    /// Performs one removal, asked for by the terminal or a leftover's
    /// clean-up. One done here is never repeated, so no confirmation of it is
    /// kept.
    fn remove_record(&mut self, sender: Sender, reserve: Reserve) -> Result<Removal, Error> {
        let key = reserve_key(reserve);
        if let Some(state) = self.removals.get_mut(&sender) {
            if state.confirmed.remove(&key) {
                return Ok(Removal::Removed);
            }
        }
        let result = match self.pairs.get_mut(&sender) {
            Some(Pair {
                phase: Phase::Live,
                dir: Some(dir),
            }) => dir.remove(reserve),
            _ => Err(not_open()),
        };
        match result {
            Ok(Removal::Removed) => {
                if let Some(state) = self.removals.get_mut(&sender) {
                    state.pending.remove(&key);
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
        if !self.removing(sender) {
            self.leaving_hears(sender, |held| Event::Released { held });
            while self.removing(sender) {
                self.advance(sender);
            }
        }
        // A removal the read left to its end may have come now.
        self.publish(sender);
    }

    /// Stops new work for `sender` and closes its directory. Removal
    /// confirmations belong to the pair and are cleared here. A pair of which
    /// nothing is left is forgotten; one that was never written, without
    /// touching the filesystem.
    pub(super) fn close_batch(&mut self, sender: Sender) -> bool {
        self.removals.remove(&sender);
        if !self.removing(sender) {
            self.update(sender, Event::Closed);
        }
        self.advance(sender);
        self.publish(sender);
        self.removing(sender)
    }

    fn removing(&self, sender: Sender) -> bool {
        self.pairs
            .get(&sender)
            .is_some_and(|pair| matches!(pair.phase, Phase::Removing(_)))
    }

    #[cfg(test)]
    fn close(&mut self, sender: Sender) {
        while self.close_batch(sender) {}
    }

    /// Snapshot one attempt per closing pair and per failed live write.
    /// A failed removal must not be picked up again in this same request.
    pub(super) fn retries(&self) -> Vec<(Sender, Option<Reserve>)> {
        let mut work = Vec::new();
        for (&sender, pair) in &self.pairs {
            if pair.phase != Phase::Live {
                work.push((sender, None));
            } else if let Some(dir) = &pair.dir {
                work.extend(dir.leftovers().into_iter().map(|r| (sender, Some(r))));
            }
        }
        work
    }

    /// True while the same directory has another batch in this attempt.
    pub(super) fn retry_batch(&mut self, (sender, record): (Sender, Option<Reserve>)) -> bool {
        if let Some(reserve) = record {
            let _ = self.remove_record(sender, reserve);
        } else {
            if !self.removing(sender) {
                self.leaving_hears(sender, |held| Event::Cleaned { held });
            }
            self.advance(sender);
        }
        self.publish(sender);
        self.removing(sender)
    }

    #[cfg(test)]
    fn retry(&mut self) {
        for item in self.retries() {
            while self.retry_batch(item) {}
        }
    }

    /// `sender`'s pair, if it is leaving, hears `event`, told whether reads
    /// hold its directory. A live one waits for no read, so its records are
    /// not looked through.
    fn leaving_hears(&mut self, sender: Sender, event: impl FnOnce(bool) -> Event) {
        let Some(pair) = self.pairs.get(&sender) else {
            return;
        };
        if !matches!(pair.phase, Phase::Held | Phase::Retained) {
            return;
        }
        self.update(sender, event(pair.held()));
    }

    fn update(&mut self, sender: Sender, event: Event) {
        let phase = self.pairs.get(&sender).map(|pair| pair.phase);
        match history_dir::update(&phase, event).state {
            Some(Some(phase)) => {
                let kept = self.pairs.entry(sender);
                kept.or_insert(Pair { phase, dir: None }).phase = phase;
            }
            Some(None) => {
                self.pairs.remove(&sender);
            }
            None => {}
        }
    }

    /// The domain keeps the current attempt until the last batch reports.
    fn advance(&mut self, sender: Sender) {
        while let Some(event) = self.carry_out(sender) {
            self.update(sender, event);
        }
    }

    /// The attempt `sender`'s pair owes made, if it owes one, and what came of
    /// it.
    fn carry_out(&mut self, sender: Sender) -> Option<Event> {
        let pair = self.pairs.get_mut(&sender)?;
        match history_dir::work(&Some(pair.phase)).into_iter().next()? {
            Work::Run(Effect::Remove(attempt)) => Some(Event::Tried(attempt, pair.close_dir()?)),
            Work::After(..) => None,
        }
    }

    fn clear_removal(&mut self, sender: Sender, reserve: Reserve) {
        let key = reserve_key(reserve);
        if let Some(state) = self.removals.get_mut(&sender) {
            state.pending.remove(&key);
            state.confirmed.remove(&key);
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

#[cfg(test)]
mod tests;
