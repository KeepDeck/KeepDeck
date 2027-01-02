//! Lists of changed files that can be read on without asking Git again. A
//! list that memory has no room for goes to a file, and never pushes out
//! another one that is being read.
use super::list::{List, Listing};
use super::range::Error;
use super::room::{Held, Room};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// Lists of one shelf.
const LISTS: usize = 64;
const MEMORY: usize = 768 * 1024;
/// In files of one shelf, and of all shelves. A descriptor is open for each.
const DISK: usize = 32 * 1024 * 1024;
const FILES: usize = 16;
const ALL_DISK: usize = 128 * 1024 * 1024;
const ALL_FILES: usize = 64;
/// How many lists are made at the same time. Each needs memory for the whole
/// answer of Git until it is put away.
const PASSES: usize = 4;

/// Exact comparisons share their list. Each explicit status observation has
/// its own continuation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Pair([u8; 32]),
    Local(u128),
}

impl From<[u8; 32]> for Key {
    fn from(snapshot: [u8; 32]) -> Self {
        Self::Pair(snapshot)
    }
}

/// What all shelves of the process share.
#[derive(Debug)]
pub struct Shared {
    dir: PathBuf,
    disk: Arc<Room>,
    passes: Arc<Room>,
}

impl Default for Shared {
    fn default() -> Self {
        Self::new(std::env::temp_dir(), ALL_DISK)
    }
}

impl Shared {
    /// `dir` is where files without a name are made.
    fn new(dir: PathBuf, disk: usize) -> Self {
        Self {
            dir,
            disk: Room::new(disk, ALL_FILES),
            passes: Room::new(0, PASSES),
        }
    }
}

#[derive(Debug, Default)]
struct Kept {
    closed: bool,
    /// The one unused for the longest time is the first.
    lists: VecDeque<(Key, Arc<List>)>,
    /// Lists that there was no place for, the latest of them.
    refused: VecDeque<(Key, Refused)>,
}

/// Why a list has no place. Git is not asked for it again in vain.
#[derive(Debug, Clone, Copy)]
enum Refused {
    /// It needs this many bytes, which others may give back.
    Room(usize),
    /// It could not be written. Only a caller that starts anew tries again.
    Disk,
}

/// Room that is taken before anything is put there.
enum Spot {
    Memory(Held),
    File(Vec<Held>),
}

#[derive(Debug)]
pub struct Shelf {
    shared: Arc<Shared>,
    memory: Arc<Room>,
    disk: Arc<Room>,
    /// One list at a time, so that two readers of it do not make it twice.
    pass: Arc<Room>,
    kept: Mutex<Kept>,
}

impl Shelf {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self::with(shared, MEMORY)
    }

    fn with(shared: Arc<Shared>, memory: usize) -> Self {
        Self {
            shared,
            memory: Room::new(memory, usize::MAX),
            disk: Room::new(DISK, FILES),
            pass: Room::new(0, 1),
            kept: Mutex::default(),
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn find(&self, key: &Key) -> Option<Arc<List>> {
        let mut kept = self.kept();
        let at = kept.lists.iter().position(|(k, _)| k == key)?;
        let entry = kept.lists.remove(at)?;
        let list = entry.1.clone();
        kept.lists.push_back(entry);
        Some(list)
    }

    /// The list under this key, or the one that `make` gets from Git. Waits
    /// without any lock for a turn to make it, until `stop` says so.
    pub fn read<E: From<Error>>(
        &self,
        key: impl Into<Key>,
        stop: &dyn Fn() -> bool,
        make: impl FnOnce() -> Result<Listing, E>,
    ) -> Result<Arc<List>, E> {
        let key = key.into();
        if let Some(list) = self.find(&key) {
            return Ok(list);
        }
        let stop = || stop() || self.kept().closed;
        let _turn = self.pass.wait(&stop).ok_or(Error::Stale)?;
        // Another reader may have made it in the meantime.
        if let Some(list) = self.find(&key) {
            return Ok(list);
        }
        let _pass = self.shared.passes.wait(&stop).ok_or(Error::Stale)?;
        let spot = match self.refused(&key) {
            None => None,
            Some(Refused::Disk) => return Err(Error::Unavailable.into()),
            Some(Refused::Room(size)) => {
                let spot = self.reserve(size, true).ok_or(Error::Unavailable)?;
                Some((size, spot))
            }
        };
        let list = Arc::new(self.put(key, make()?, spot)?);
        self.keep(key, list.clone())?;
        Ok(list)
    }

    fn refused(&self, key: &Key) -> Option<Refused> {
        let kept = self.kept();
        let found = kept.refused.iter().find(|(k, _)| k == key);
        found.map(|(_, why)| *why)
    }

    /// Try again what the disk has failed to write or to give back. Only for a
    /// caller that starts anew: reading on must not ask Git each time.
    pub fn start_anew(&self, snapshot: &[u8; 32]) {
        let key = Key::Pair(*snapshot);
        let mut kept = self.kept();
        kept.refused
            .retain(|(k, why)| *k != key || !matches!(why, Refused::Disk));
        let broken = |(k, list): &(Key, Arc<List>)| *k == key && list.is_broken();
        let at = kept.lists.iter().position(broken);
        let gone = at.and_then(|at| kept.lists.remove(at));
        drop(kept);
        drop(gone);
    }

    /// Let go of every list and take no more. A list that is still being
    /// read is gone after that.
    pub fn close(&self) {
        let mut kept = self.kept();
        kept.closed = true;
        kept.refused.clear();
        let gone = std::mem::take(&mut kept.lists);
        drop(kept);
        drop(gone);
    }

    fn keep(&self, key: Key, list: Arc<List>) -> Result<(), Error> {
        let mut kept = self.kept();
        if kept.closed {
            return Err(Error::Stale);
        }
        kept.refused.retain(|(k, _)| *k != key);
        let gone = (kept.lists.len() == LISTS).then(|| kept.lists.pop_front());
        kept.lists.push_back((key, list));
        drop(kept);
        drop(gone);
        Ok(())
    }

    /// `spot` is for a list of exactly that many bytes.
    fn put(&self, key: Key, listing: Listing, spot: Option<(usize, Spot)>) -> Result<List, Error> {
        let size = listing.size();
        let spot = spot.filter(|(taken, _)| *taken == size);
        let mut spot = match spot {
            Some((_, spot)) => Some(spot),
            None => self.reserve(size, true),
        };
        let mut why = Refused::Room(size);
        if let Some(Spot::File(held)) = spot {
            match listing.in_file(&self.shared.dir, held) {
                Ok(list) => return Ok(list),
                // The disk can be full. Memory may still have room.
                Err(_) => {
                    why = Refused::Disk;
                    spot = self.reserve(size, false);
                }
            }
        }
        if let Some(Spot::Memory(held)) = spot {
            return Ok(listing.in_memory(held));
        }
        let mut kept = self.kept();
        kept.refused.retain(|(k, _)| *k != key);
        if kept.refused.len() == LISTS {
            kept.refused.pop_front();
        }
        kept.refused.push_back((key, why));
        Err(Error::Unavailable)
    }

    /// Memory first, then the disk, then the place of a cold list.
    fn reserve(&self, size: usize, disk: bool) -> Option<Spot> {
        loop {
            if let Some(held) = self.memory.take(size) {
                return Some(Spot::Memory(held));
            }
            if let Some(held) = disk.then(|| self.file(size)).flatten() {
                return Some(Spot::File(held));
            }
            if !self.make_room(size, disk) {
                return None;
            }
        }
    }

    fn file(&self, size: usize) -> Option<Vec<Held>> {
        Some(vec![self.disk.take(size)?, self.shared.disk.take(size)?])
    }

    /// Let go of the list unused for the longest time, but only when that leads
    /// to a place in the end. Lists that are being read give none back, and
    /// other shelves keep theirs.
    fn make_room(&self, size: usize, disk: bool) -> bool {
        let mut kept = self.kept();
        let cold = |list: &Arc<List>| Arc::strong_count(list) == 1;
        let sizes = |file: bool| {
            let lists = kept.lists.iter().map(|(_, list)| list);
            let lists = lists.filter(move |list| list.is_file() == file && cold(list));
            lists.map(|list| list.size())
        };
        let files = sizes(true).count();
        let fits = |room: &Room, file| {
            let (bytes, pieces) = room.free();
            size <= bytes + sizes(file).sum::<usize>() && (pieces > 0 || files > 0)
        };
        let memory = fits(&self.memory, false);
        let disk = disk && fits(&self.disk, true) && fits(&self.shared.disk, true);
        let helps = |list: &Arc<List>| cold(list) && if list.is_file() { disk } else { memory };
        let at = kept.lists.iter().position(|(_, list)| helps(list));
        let gone = at.and_then(|at| kept.lists.remove(at));
        drop(kept);
        gone.is_some()
    }
}

#[cfg(test)]
mod tests;
