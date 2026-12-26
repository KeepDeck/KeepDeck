//! The board store's base (§7 "Жизнь базы"): the claimed root, the ONE
//! database in it and its life, and the backup ticker.
//!
//! The database opens once and stays open for as long as the base lives, or
//! a board or a call in flight holds a lease of it; then its log is folded
//! in and the claim let go. Until it has opened there is no lease, and a
//! delete opens it for itself, under a claim of its own. What a board
//! follows of its store — its state and the generation of its file — is
//! published under the store's lock by every step that changes it.

pub mod ports;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::watch;
use ts_rs::TS;

use crate::domain::machine::{Deleted, Store as Standing};
use crate::infrastructure::store::{self as db, Applied, ChangeSet, Store, StoreError, StoreStatus, StoredBoard};
pub use ports::{Claim, ClaimRefusal, ClaimStep, Claimed, Fence};

type StoreResult<T> = Result<T, StoreError>;

/// How often the backup ticker asks whether a backup is due; when one is
/// due is the store's rule (`Store::backup_due`).
const BACKUP_TICK: Duration = Duration::from_secs(5 * 60);
/// How long after a database opens its first tick waits: not at the moment
/// of enable, when the first calls are the page's.
const FIRST_BACKUP_AFTER: Duration = Duration::from_secs(60);

/// What a board follows of its store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseFacts {
    pub store: Standing,
    pub generation: u64,
}

/// Why a board's rows were not deleted: they stay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteFault {
    /// Made for another file than the one in place, of `generation`:
    /// nothing was done.
    Stale { generation: u64 },
    /// The root could not be claimed for a delete with no live database.
    Claim(ClaimRefusal),
    /// The database would not open, or would not let the rows go.
    Store(StoreError),
}

/// Why the boards could not be opened: a code the page words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Enabling {
    /// The store's root could not be claimed.
    Claim { refusal: ClaimRefusal },
    /// The database would not open.
    Store { error: StoreError },
    /// There is no place to keep the store: the app has no home for it.
    NoRoot,
}

/// The base, held by the app and by every board's store port alike: a
/// handle, cheap to clone.
#[derive(Clone)]
pub struct Base(Arc<Inner>);

struct Inner {
    root: PathBuf,
    claim: Arc<dyn Claim>,
    /// The database, once the boards have opened.
    db: Mutex<Option<Arc<Database>>>,
    /// Held by opening the boards while it claims, and by a delete with no
    /// open database for as long as its claim: the two never claim at once.
    claiming: Mutex<()>,
    facts: watch::Sender<BaseFacts>,
}

/// The database and the claim on its root, held together. Fields drop in
/// order: the store closes — its log folded in — then the claim goes.
struct Database {
    store: Mutex<Store>,
    _claimed: Claimed,
}

/// The store held open: a board holds one for its life, a call in flight
/// its own.
#[derive(Clone)]
pub struct Lease {
    db: Arc<Database>,
    inner: Arc<Inner>,
}

impl Base {
    pub fn new(root: impl Into<PathBuf>, claim: Arc<dyn Claim>) -> Base {
        // Until the first publish the store has not said whether its file
        // takes writes.
        let facts = watch::Sender::new(BaseFacts { store: Standing::Pending, generation: 1 });
        Base(Arc::new(Inner { root: root.into(), claim, db: Mutex::default(), claiming: Mutex::new(()), facts }))
    }

    pub fn root(&self) -> &Path {
        &self.0.root
    }

    /// What a board follows of the store: the latest, then each change.
    pub fn facts(&self) -> watch::Receiver<BaseFacts> {
        self.0.facts.subscribe()
    }

    /// Open the boards' database — open already is what was asked: the root
    /// claimed, and the store opened.
    pub fn enable(&self) -> Result<(), Enabling> {
        let inner = &self.0;
        let _claiming = lock(&inner.claiming);
        if lock(&inner.db).is_some() {
            return Ok(());
        }
        let claimed = inner.claim.claim(&inner.root).map_err(|refusal| Enabling::Claim { refusal })?;
        // Damage or a newer schema is no failure to enable: the store opens
        // in the state that says so. A schema this build moves forward is
        // copied first; a copy that cannot be taken fails the enable.
        let store = Store::open(&inner.root).map_err(|error| Enabling::Store { error })?;
        let db = Arc::new(Database { store: Mutex::new(store), _claimed: claimed });
        *lock(&inner.db) = Some(Arc::clone(&db));
        publish(inner, &mut lock(&db.store));
        ticker(Arc::downgrade(inner));
        Ok(())
    }

    /// The store held open, once the boards have opened.
    pub fn lease(&self) -> StoreResult<Lease> {
        let db = lock(&self.0.db).clone().ok_or(StoreError::Off)?;
        Ok(Lease { db, inner: Arc::clone(&self.0) })
    }

    /// The generation of the store's file: read under its lock — the one a
    /// replacement takes — once the database is open; the one it will open at
    /// before that. It cannot fail: a board being deleted waits on it.
    pub fn generation(&self) -> u64 {
        match self.lease() {
            Ok(lease) => lease.generation(),
            Err(_) => self.0.facts.borrow().generation,
        }
    }

    /// `op` on the open store, with no generation asked: the agents' search,
    /// which reads the store's index rather than a board. A step that changes
    /// what a board follows goes through its own method, which changes the
    /// base's flags with it; whatever `op` does, a file it replaced or damage
    /// it met is published all the same — a panic on the way included.
    pub fn with_store<T>(&self, op: impl FnOnce(&mut Store) -> StoreResult<T>) -> StoreResult<T> {
        self.lease()?.run(op)
    }

    pub fn status(&self) -> StoreResult<StoreStatus> {
        self.keep(Store::status)
    }

    pub fn restore(&self, at: i64, now_ms: i64) -> StoreResult<()> {
        self.keep(|store| store.restore_backup(at, now_ms))
    }

    pub fn start_empty(&self, now_ms: i64) -> StoreResult<()> {
        self.keep(|store| store.start_empty(now_ms))
    }

    /// A housekeeping step under the store's lock; what a board follows is
    /// published in the same step, whatever it did: a generation raised by a
    /// replacement that then failed is never left unsaid.
    fn keep<T>(&self, op: impl FnOnce(&mut Store) -> StoreResult<T>) -> StoreResult<T> {
        let lease = self.lease()?;
        let mut store = lock(&lease.db.store);
        let result = op(&mut store);
        publish(&self.0, &mut store);
        result
    }

    /// Delete the workspace's board — its rows: through the open database,
    /// under `generation`, the file the asking board follows — a call made
    /// for another file than the one in place does nothing at all; with none
    /// open, under a claim taken for it and let go. Nothing stored is nothing
    /// to delete, and nothing is claimed for it. No file is touched: the
    /// board files a workspace had before the database stay where they are,
    /// unread.
    pub fn delete(&self, workspace: &str, generation: u64) -> Result<Deleted, DeleteFault> {
        if let Ok(lease) = self.lease() {
            return self.delete_live(&lease, workspace, generation);
        }
        let _claiming = lock(&self.0.claiming);
        // Opened while this waited for the claim: through it, then.
        if let Ok(lease) = self.lease() {
            return self.delete_live(&lease, workspace, generation);
        }
        let root = &self.0.root;
        if fs::symlink_metadata(root.join(db::db::DB_FILE)).is_err() {
            return Ok(Deleted::Cold);
        }
        let _claimed = self.0.claim.claim(root).map_err(DeleteFault::Claim)?;
        // Opened as the next enable opens it: a schema this build moves
        // forward is moved forward here.
        let mut store = Store::open(root).map_err(DeleteFault::Store)?;
        let rows = store.drop_workspace(workspace);
        store.close();
        rows.map_err(DeleteFault::Store)?;
        Ok(Deleted::Cold)
    }

    fn delete_live(&self, lease: &Lease, workspace: &str, generation: u64) -> Result<Deleted, DeleteFault> {
        let deleted = lease.run(|store| store.at(generation)?.drop_workspace(workspace));
        match deleted {
            Ok(_) => Ok(Deleted::Live),
            Err(StoreError::Stale { generation }) => Err(DeleteFault::Stale { generation }),
            Err(error) => Err(DeleteFault::Store(error)),
        }
    }
}

impl Lease {
    /// `op` on the store under its lock; a file it replaced, or damage it
    /// met, is published — before a panic it raised goes on.
    fn run<T>(&self, op: impl FnOnce(&mut Store) -> StoreResult<T>) -> StoreResult<T> {
        let mut store = lock(&self.db.store);
        let was = (store.unusable().is_some(), store.generation());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| op(&mut store)));
        if (store.unusable().is_some(), store.generation()) != was {
            publish(&self.inner, &mut store);
        }
        result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }

    /// The workspace's board, read under `generation`.
    pub fn load(&self, workspace: &str, generation: u64) -> StoreResult<Option<StoredBoard>> {
        self.run(|store| store.at(generation)?.load_workspace(workspace))
    }

    /// `change` written under `generation`, unless what it is for is fenced
    /// off.
    pub fn write(&self, fence: &dyn Fence, change: &ChangeSet, generation: u64, writers: &BTreeSet<String>) -> StoreResult<Applied> {
        self.run(|store| {
            let store = store.at(generation)?;
            admitted(fence, change, writers)?;
            store.apply(change)
        })
    }

    /// The generation of the store's file, read under its lock — a lock a
    /// panic left behind included.
    pub fn generation(&self) -> u64 {
        lock(&self.db.store).generation()
    }
}

/// What a board follows, read under the store's lock and published. Every
/// step that changes the generation publishes it before it lets the lock go,
/// so a board that learns a generation from an answer has its fact on the
/// way.
/// Its followers are told only of a change: a step that leaves the facts as
/// they were — a status read among them — wakes nobody, so nothing that
/// follows them and reads the store wakes itself.
fn publish(inner: &Inner, store: &mut Store) {
    let standing = match store.unusable() {
        Some(StoreError::Missing { .. }) => Standing::Missing,
        Some(StoreError::SchemaTooNew { .. }) => Standing::TooNew,
        Some(_) => Standing::Damaged,
        None => Standing::Ready,
    };
    let now = BaseFacts { store: standing, generation: store.generation() };
    inner.facts.send_if_modified(|facts| {
        let changed = *facts != now;
        *facts = now;
        changed
    });
}

/// A writer can release a task or move it to another team. Check the
/// writers as well as the final assignments, never historical signatures.
/// Check the workspace last so its deletion takes precedence over a team.
fn admitted(fence: &dyn Fence, change: &ChangeSet, writers: &BTreeSet<String>) -> StoreResult<()> {
    let board = &change.board;
    let assigned = board.tasks.iter().filter_map(|task| task.team_id.as_ref());
    let teams_live = writers.iter().chain(assigned).all(|team| fence.admits(&board.workspace, Some(team)));
    if !fence.admits(&board.workspace, None) {
        return Err(StoreError::Forgotten);
    }
    if !teams_live {
        return Err(StoreError::StaleTeams);
    }
    Ok(())
}

/// The backup ticker, started when the database opens: each tick asks for a
/// backup, until the base is gone.
fn ticker(base: Weak<Inner>) {
    let spawned = std::thread::Builder::new().name("tasks-backup".into()).spawn(move || {
        std::thread::sleep(FIRST_BACKUP_AFTER);
        loop {
            let Some(base) = base.upgrade().map(Base) else { return };
            if let Ok(lease) = base.lease() {
                backup_once(&lease);
            }
            drop(base);
            std::thread::sleep(BACKUP_TICK);
        }
    });
    if let Err(error) = spawned {
        log::warn!("tasks: no backup ticker: {error}");
    }
}

/// One tick: decided under the store's lock, copied without it — no call
/// waits on a backup being taken. Damage the check found is published.
fn backup_once(lease: &Lease) {
    let job = match lease.run(|store| store.backup_due(now_ms())) {
        Ok(Some(job)) => job,
        Ok(None) => return,
        Err(error) => return log::warn!("tasks: backup not taken: {error:?}"),
    };
    match job.take() {
        Ok(taken) => {
            lock(&lease.db.store).backup_taken(&job);
            log::info!("tasks: backup taken at {}", taken.path.display());
        }
        Err(error) => log::warn!("tasks: backup failed: {error:?}"),
    }
}

/// The wall clock in ms since the epoch — what a backup is named after.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A lock that outlives a panic under it: one call that panicked must not
/// turn every later call into a panic too. What it was doing is the store's
/// transaction to have rolled back.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| {
        log::error!("tasks: a task operation panicked; carrying on");
        poisoned.into_inner()
    })
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
