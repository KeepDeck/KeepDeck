//! The board store's base (§7 "Жизнь базы"): the claimed root, the ONE
//! database in it and its life, the backup ticker, and the board files the
//! database replaced.
//!
//! A board instance holds the database open by a lease for as long as it
//! lives, and a call in flight holds its own: turning the boards off only
//! says no new lease is had, and the database closes with its last holder —
//! its log folded in, then the claim let go, then the base told it closed.
//! Turning the boards on attaches to a database still held open, or waits
//! for one closing to be closed before it claims the root again, so one
//! process never claims its own root twice. What a board follows of its
//! store — its state, the generation of its file, whether a recovery is
//! open — is published under the store's lock by every step that changes
//! it.

pub mod files;
pub mod ports;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use tokio::sync::watch;

use crate::domain::machine::{Deleted, Store as Standing, Writable};
use crate::infrastructure::store::{self as db, Applied, ChangeSet, LegacyBoard, MigrationSource, MigrationState, Store, StoreError, StoreStatus, StoredBoard};
pub use ports::{Claim, ClaimRefusal, ClaimStep, Claimed, Fence, Writer};

type StoreResult<T> = Result<T, StoreError>;

/// How often the backup ticker asks whether a backup is due; when one is
/// due is the store's rule (`Store::backup_due`).
const BACKUP_TICK: Duration = Duration::from_secs(5 * 60);
/// How long after a database opens its first tick waits: not at the moment
/// of enable, when the first calls are the page's.
const FIRST_BACKUP_AFTER: Duration = Duration::from_secs(60);
/// How long turning the boards on, or a delete with none live, waits for the
/// last database to finish closing — its log folded in under SQLite's own
/// patience — before it says so.
const CLOSING_PATIENCE: Duration = Duration::from_secs(10);

/// What a board follows of its store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseFacts {
    pub store: Standing,
    pub generation: u64,
    /// A restore or a start over put a file in place whose boards have not
    /// moved in yet: turning the boards off waits for it to close.
    pub recovering: bool,
}

/// Why a board's rows were not deleted: they stay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteFault {
    /// Made for another file than the one in place, of `generation`:
    /// nothing was done.
    Stale { generation: u64 },
    /// The root could not be claimed for a delete with no live database.
    Claim(ClaimRefusal),
    /// The files or the rows would not go; the world's words as data.
    Failed { detail: String },
}

/// Why the boards were not turned off for their boards to retire: a
/// recovery is open, and its move needs them on to close it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recovering;

/// Why the boards could not be turned on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Enabling {
    Claim(ClaimRefusal),
    /// The last database was still closing when the wait for it ran out.
    Closing,
    Store(StoreError),
}

/// The base, held by the app and by every board's store port alike: a
/// handle, cheap to clone.
#[derive(Clone)]
pub struct Base(Arc<Inner>);

struct Inner {
    root: PathBuf,
    claim: Arc<dyn Claim>,
    state: Mutex<State>,
    /// Held from a claim to its release by turning the boards on and by a
    /// delete with no live database: the two never claim at once.
    claiming: Mutex<()>,
    /// Every read and write of the board files.
    files: Mutex<()>,
    facts: watch::Sender<BaseFacts>,
}

struct State {
    /// The database, held while the boards are on.
    on: Option<Arc<Database>>,
    /// The last database opened, alive as long as anything holds it.
    last: Weak<Database>,
    /// Says when the last database has closed.
    closed: Option<Arc<Closed>>,
    /// The generation of the store's file, as last published.
    generation: u64,
    recovering: bool,
    /// The last move of the boards into the database was thrown away: it
    /// failed. Cleared by the next import, an activation, or a new file.
    move_failed: bool,
}

/// The database and the claim on its root, held together. Fields drop in
/// order: the store closes — its log folded in — then the claim goes, then
/// the last field says it is closed, a panic on the way included.
struct Database {
    store: Mutex<Store>,
    _claimed: Claimed,
    _closing: Closing,
}

/// Says the database closed when it drops.
struct Closing(Arc<Closed>);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[derive(Default)]
struct Closed {
    done: Mutex<bool>,
    now: Condvar,
}

impl Closed {
    fn close(&self) {
        *lock(&self.done) = true;
        self.now.notify_all();
    }

    /// Whether it closed within `patience`.
    fn wait(&self, patience: Duration) -> bool {
        let done = lock(&self.done);
        let (done, _) = self.now.wait_timeout_while(done, patience, |done| !*done).unwrap_or_else(PoisonError::into_inner);
        *done
    }
}

/// The store held open: a board holds one for its life, a call in flight
/// its own, and the database stays open while any is held.
#[derive(Clone)]
pub struct Lease {
    db: Arc<Database>,
    inner: Arc<Inner>,
}

impl Base {
    pub fn new(root: impl Into<PathBuf>, claim: Arc<dyn Claim>) -> Base {
        let state = State { on: None, last: Weak::new(), closed: None, generation: 1, recovering: false, move_failed: false };
        let facts = watch::Sender::new(BaseFacts { store: Standing::Ready { writable: Writable::Pending }, generation: 1, recovering: false });
        Base(Arc::new(Inner { root: root.into(), claim, state: Mutex::new(state), claiming: Mutex::new(()), files: Mutex::new(()), facts }))
    }

    pub fn root(&self) -> &Path {
        &self.0.root
    }

    /// What a board follows of the store: the latest, then each change.
    pub fn facts(&self) -> watch::Receiver<BaseFacts> {
        self.0.facts.subscribe()
    }

    /// Turn the boards on — on already is what was asked. A database still
    /// held open is attached to; otherwise the last one is waited for to be
    /// closed, the root claimed, and the store opened at the generation the
    /// base knew, so its count never goes back.
    pub fn enable(&self) -> Result<(), Enabling> {
        let inner = &self.0;
        let _claiming = lock(&inner.claiming);
        let (closed, generation) = {
            let mut state = lock(&inner.state);
            if state.on.is_some() {
                return Ok(());
            }
            if let Some(db) = state.last.upgrade() {
                state.on = Some(Arc::clone(&db));
                drop(state);
                publish(inner, &mut lock(&db.store), |_, _| {});
                return Ok(());
            }
            (state.closed.clone(), state.generation)
        };
        if closed.is_some_and(|closed| !closed.wait(CLOSING_PATIENCE)) {
            return Err(Enabling::Closing);
        }
        let claimed = inner.claim.claim(&inner.root).map_err(Enabling::Claim)?;
        // Damage or a newer schema is no failure to enable: the store opens
        // in the state that says so. A schema this build moves forward is
        // copied first; a copy that cannot be taken fails the enable.
        let store = Store::open_at(&inner.root, generation).map_err(Enabling::Store)?;
        let closed = Arc::new(Closed::default());
        let db = Arc::new(Database { store: Mutex::new(store), _claimed: claimed, _closing: Closing(Arc::clone(&closed)) });
        ticker(Arc::downgrade(inner), Arc::downgrade(&db));
        {
            let mut state = lock(&inner.state);
            state.on = Some(Arc::clone(&db));
            state.last = Arc::downgrade(&db);
            state.closed = Some(closed);
        }
        publish(inner, &mut lock(&db.store), |_, _| {});
        Ok(())
    }

    /// Turn the boards off: no new lease is had. The database closes with
    /// its last holder — at once, or once a write already in it lands.
    pub fn disable(&self) {
        // Let go outside the lock: closing the last holder's database must
        // not keep a waiting enable from its patience.
        let held = lock(&self.0.state).on.take();
        drop(held);
    }

    /// Turn the boards off for their boards to retire, unless a recovery is
    /// open: under the store's lock — the one a replacement takes — and then
    /// the state's, so no recovery opens once the switch is off, and the
    /// generation the boards retire under is the file's at that moment. With
    /// no database alive no file can be replaced: the generation is the last
    /// the base knew. The database closes with its last holder, outside both.
    pub fn retire(&self) -> Result<u64, Recovering> {
        let Some(lease) = self.live() else { return Ok(lock(&self.0.state).generation) };
        let store = lock(&lease.db.store);
        let held = {
            let mut state = lock(&self.0.state);
            if state.recovering {
                return Err(Recovering);
            }
            state.on.take()
        };
        let generation = store.generation();
        drop(store);
        drop((lease, held));
        Ok(generation)
    }

    /// The store held open, while the boards are on.
    pub fn lease(&self) -> StoreResult<Lease> {
        let db = lock(&self.0.state).on.clone().ok_or(StoreError::Off)?;
        Ok(Lease { db, inner: Arc::clone(&self.0) })
    }

    /// The generation of the store's file: read under its lock — the one a
    /// replacement takes — while a database is alive, whatever the switch
    /// says; the last the base knew when none is. It cannot fail: a board
    /// turning off or deleting waits on it.
    pub fn generation(&self) -> u64 {
        match self.live() {
            Some(lease) => lease.generation(),
            None => lock(&self.0.state).generation,
        }
    }

    /// The database alive, whatever the switch says.
    fn live(&self) -> Option<Lease> {
        let state = lock(&self.0.state);
        let db = state.on.clone().or_else(|| state.last.upgrade())?;
        Some(Lease { db, inner: Arc::clone(&self.0) })
    }

    /// `op` on the open store, with no generation asked: the page's reads,
    /// until the boards' machines take them over. A step that changes what a
    /// board follows goes through its own method, which changes the base's
    /// flags with it; whatever `op` does, a file it replaced or damage it met
    /// is published all the same — a panic on the way included.
    pub fn with_store<T>(&self, op: impl FnOnce(&mut Store) -> StoreResult<T>) -> StoreResult<T> {
        self.lease()?.run(op)
    }

    /// A change the page writes, unless what it is for is fenced off.
    pub fn apply(&self, fence: &dyn Fence, writer: &Writer, change: &ChangeSet) -> StoreResult<Applied> {
        self.lease()?.run(|store| {
            admitted(store, fence, writer, change)?;
            store.apply(change)
        })
    }

    pub fn status(&self) -> StoreResult<StoreStatus> {
        self.keep(Store::status, |_, _| {})
    }

    pub fn import(&self, boards: &[StoredBoard], sources: &[MigrationSource]) -> StoreResult<()> {
        self.keep(|store| store.import(boards, sources), |state, _| state.move_failed = false)
    }

    pub fn activate(&self) -> StoreResult<()> {
        self.keep(Store::activate_migration, |state, _| {
            state.move_failed = false;
            state.recovering = false;
        })
    }

    /// An import not activated thrown away: the files stay the source. The
    /// move it was part of may go on — one cut short starts over — so it
    /// says nothing of how the move ends.
    pub fn discard(&self) -> StoreResult<()> {
        self.keep(Store::discard_migration, |_, _| {})
    }

    /// The move of the boards into the database ended without them moving
    /// in — failed, thrown, or met a store it cannot use: the recovery it
    /// was for closes, and the store takes no board's write until a move
    /// succeeds. What it left behind is the store's own to throw away.
    pub fn move_failed(&self) -> StoreResult<()> {
        let lease = self.lease()?;
        let mut store = lock(&lease.db.store);
        publish(&self.0, &mut store, |state, _| {
            state.move_failed = true;
            state.recovering = false;
        });
        Ok(())
    }

    pub fn restore(&self, at: i64, now_ms: i64) -> StoreResult<()> {
        self.replace(|store| store.restore_backup(at, now_ms))
    }

    pub fn start_empty(&self, now_ms: i64) -> StoreResult<()> {
        self.replace(|store| store.start_empty(now_ms))
    }

    /// The store's file replaced by `op`, opening a recovery — unless the
    /// boards were turned off while it waited for the store's lock: a
    /// recovery opened then would have no move to close it.
    fn replace(&self, op: impl FnOnce(&mut Store) -> StoreResult<()>) -> StoreResult<()> {
        self.keep(
            |store| {
                if lock(&self.0.state).on.is_none() {
                    return Err(StoreError::Off);
                }
                op(store)
            },
            new_file,
        )
    }

    /// A housekeeping step under the store's lock: `then` changes the
    /// base's flags when it went through, and what a board follows is
    /// published, whatever it did.
    fn keep<T>(&self, op: impl FnOnce(&mut Store) -> StoreResult<T>, then: impl FnOnce(&mut State, bool)) -> StoreResult<T> {
        let lease = self.lease()?;
        let mut store = lock(&lease.db.store);
        let result = op(&mut store);
        match &result {
            Ok(_) => publish(&self.0, &mut store, then),
            Err(_) => publish(&self.0, &mut store, |_, _| {}),
        }
        result
    }

    /// Every board file, read at once for the move.
    pub fn legacy_boards(&self) -> StoreResult<Vec<LegacyBoard>> {
        let _lease = self.lease()?;
        let _files = lock(&self.0.files);
        files::legacy_boards(&self.0.root).map_err(|detail| StoreError::Io { detail })
    }

    /// The database is the source: every board file left becomes its copy.
    pub fn retire_legacy(&self) -> StoreResult<()> {
        let _lease = self.lease()?;
        let _files = lock(&self.0.files);
        for board in files::legacy_boards(&self.0.root).map_err(|detail| StoreError::Io { detail })? {
            files::retire(&self.0.root, &board).map_err(|detail| StoreError::Io { detail })?;
        }
        Ok(())
    }

    /// Delete the workspace's board — its files, then its rows — under
    /// `generation` when a board asks: through the live database, whatever
    /// the switch says; with none, under a claim taken for it and let go.
    /// Nothing stored is nothing to delete, and nothing is claimed for it.
    ///
    /// One order for every way: a call made for another file than the one
    /// in place does nothing at all; the files go first, whatever the
    /// database would answer; and the rows go last, so a delete refused has
    /// left the rows — the board — where they were.
    pub fn delete(&self, workspace: &str, generation: Option<u64>) -> Result<Deleted, DeleteFault> {
        let failed = |detail: String| DeleteFault::Failed { detail };
        files::require_safe(workspace).map_err(failed)?;
        if let Some(lease) = self.live() {
            return self.delete_live(&lease, workspace, generation);
        }
        let _claiming = lock(&self.0.claiming);
        // Turned on while this waited for the claim: through it, then.
        if let Some(lease) = self.live() {
            return self.delete_live(&lease, workspace, generation);
        }
        let (closed, known) = {
            let state = lock(&self.0.state);
            (state.closed.clone(), state.generation)
        };
        if generation.is_some_and(|generation| generation != known) {
            return Err(DeleteFault::Stale { generation: known });
        }
        if closed.is_some_and(|closed| !closed.wait(CLOSING_PATIENCE)) {
            return Err(failed("the task database is still closing".into()));
        }
        let root = &self.0.root;
        let database = fs::symlink_metadata(root.join(db::db::DB_FILE)).is_ok();
        if !database && !files::stand(root, workspace) {
            return Ok(Deleted::Cold);
        }
        let _claimed = self.0.claim.claim(root).map_err(DeleteFault::Claim)?;
        self.remove_files(workspace).map_err(failed)?;
        if database {
            // Opened as the next enable opens it: a schema this build moves
            // forward is moved forward here.
            let mut store = Store::open_at(root, known).map_err(|e| failed(e.to_string()))?;
            let rows = store.drop_workspace(workspace);
            store.close();
            rows.map_err(|e| kept(workspace, e))?;
        }
        Ok(Deleted::Cold)
    }

    fn delete_live(&self, lease: &Lease, workspace: &str, generation: Option<u64>) -> Result<Deleted, DeleteFault> {
        let deleted = lease.run(|store| {
            let store = match generation {
                Some(generation) => store.at(generation)?,
                None => store,
            };
            // Under the store's lock, so no write lands between the two.
            if let Err(detail) = self.remove_files(workspace) {
                return Ok(Err(detail));
            }
            store.drop_workspace(workspace).map(|_| Ok(()))
        });
        match deleted {
            Ok(Ok(())) => Ok(Deleted::Live),
            Ok(Err(detail)) => Err(DeleteFault::Failed { detail }),
            Err(StoreError::Stale { generation }) => Err(DeleteFault::Stale { generation }),
            Err(error) => Err(kept(workspace, error)),
        }
    }

    fn remove_files(&self, workspace: &str) -> Result<(), String> {
        let _files = lock(&self.0.files);
        files::remove(&self.0.root, workspace)
    }
}

/// The two new files a restore and a start over put in place: a failed
/// move was the old file's, and a file whose boards have not moved in is a
/// recovery still open.
fn new_file(state: &mut State, active: bool) {
    state.move_failed = false;
    state.recovering = !active;
}

impl Lease {
    /// `op` on the store under its lock; a file it replaced, or damage it
    /// met, is published — before a panic it raised goes on.
    fn run<T>(&self, op: impl FnOnce(&mut Store) -> StoreResult<T>) -> StoreResult<T> {
        let mut store = lock(&self.db.store);
        let was = (store.unusable().is_some(), store.generation());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| op(&mut store)));
        if (store.unusable().is_some(), store.generation()) != was {
            publish(&self.inner, &mut store, |_, _| {});
        }
        result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }

    /// The workspace's board, read under `generation`.
    pub fn load(&self, workspace: &str, generation: u64) -> StoreResult<Option<StoredBoard>> {
        self.run(|store| store.at(generation)?.load_workspace(workspace))
    }

    /// `change` written under `generation`, unless what it is for is fenced
    /// off.
    pub fn write(&self, fence: &dyn Fence, writer: &Writer, change: &ChangeSet, generation: u64) -> StoreResult<Applied> {
        self.run(|store| {
            let store = store.at(generation)?;
            admitted(store, fence, writer, change)?;
            store.apply(change)
        })
    }

    /// The generation of the store's file, read under its lock — a lock a
    /// panic left behind included.
    pub fn generation(&self) -> u64 {
        lock(&self.db.store).generation()
    }
}

/// What a board follows, read under the store's lock and published: the
/// base's flags changed by `change` first, and its copy of the generation
/// refreshed in the same step. Its followers are told only of a change: a
/// step that leaves the facts as they were — a status read among them —
/// wakes nobody, so nothing that follows them and reads the store wakes
/// itself.
fn publish(inner: &Inner, store: &mut Store, change: impl FnOnce(&mut State, bool)) {
    let migration = store.unusable().is_none().then(|| store.migration_state());
    let active = matches!(migration, Some(Ok(MigrationState::Active)));
    let mut state = lock(&inner.state);
    change(&mut state, active);
    state.generation = store.generation();
    let standing = match store.unusable() {
        Some(StoreError::Missing { .. }) => Standing::Missing,
        Some(StoreError::SchemaTooNew { .. }) => Standing::TooNew,
        Some(_) => Standing::Damaged,
        None if active => Standing::Ready { writable: Writable::Writable },
        None if state.move_failed => Standing::Ready { writable: Writable::Failed },
        None => Standing::Ready { writable: Writable::Pending },
    };
    let now = BaseFacts { store: standing, generation: state.generation, recovering: state.recovering };
    inner.facts.send_if_modified(|facts| {
        let changed = *facts != now;
        *facts = now;
        changed
    });
}

/// The fence's questions about one change: the writer, the workspace of
/// each board it writes — the store's word once the board exists — and the
/// team of each task on one.
fn admitted(store: &mut Store, fence: &dyn Fence, writer: &Writer, change: &ChangeSet) -> StoreResult<()> {
    if !fence.admits(writer) {
        return Err(StoreError::Forgotten);
    }
    for board in &change.boards {
        let workspace = match &board.workspace {
            Some(workspace) => Some(workspace.clone()),
            None => store.workspace_of(&board.board)?,
        };
        let Some(workspace) = workspace else { continue };
        if !fence.admits(&Writer::workspace(&workspace)) {
            return Err(StoreError::Forgotten);
        }
        for team in board.tasks.iter().filter_map(|task| task.team_id.clone()) {
            if !fence.admits(&Writer { workspace: workspace.clone(), team: Some(team), pane: None }) {
                return Err(StoreError::Forgotten);
            }
        }
    }
    Ok(())
}

/// The database refused to delete the rows: they stay.
fn kept(workspace: &str, error: StoreError) -> DeleteFault {
    DeleteFault::Failed { detail: format!("the task database kept the board of {workspace}: {error}") }
}

/// One ticker per database, started when it opens: while the boards are on
/// with it, each tick asks for a backup; while they are off, it waits; once
/// the database or the base is gone, it ends.
fn ticker(base: Weak<Inner>, db: Weak<Database>) {
    let spawned = std::thread::Builder::new().name("tasks-backup".into()).spawn(move || {
        std::thread::sleep(FIRST_BACKUP_AFTER);
        loop {
            let (Some(base), Some(db)) = (base.upgrade(), db.upgrade()) else { return };
            if lock(&base.state).on.as_ref().is_some_and(|on| Arc::ptr_eq(on, &db)) {
                backup_once(&base, &db);
            }
            drop((base, db));
            std::thread::sleep(BACKUP_TICK);
        }
    });
    if let Err(error) = spawned {
        log::warn!("tasks: no backup ticker: {error}");
    }
}

/// One tick: decided under the store's lock, copied without it — no call
/// waits on a backup being taken. Damage the check found is published.
fn backup_once(base: &Arc<Inner>, db: &Arc<Database>) {
    let lease = Lease { db: Arc::clone(db), inner: Arc::clone(base) };
    let job = match lease.run(|store| store.backup_due(now_ms())) {
        Ok(Some(job)) => job,
        Ok(None) => return,
        Err(error) => return log::warn!("tasks: backup not taken: {error}"),
    };
    match job.take() {
        Ok(taken) => {
            lock(&db.store).backup_taken(&job);
            log::info!("tasks: backup taken at {}", taken.path.display());
        }
        Err(error) => log::warn!("tasks: backup failed: {error}"),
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
