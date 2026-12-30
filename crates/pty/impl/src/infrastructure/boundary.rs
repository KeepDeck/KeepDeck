//! The start boundary: one record per admitted launch attempt — admitted,
//! process exists, cancelled — changed only under that record's lock. The
//! spawn door holds the lock across the whole OS spawn and the handle's
//! transfer to the table, so a Close's cancel can never find a launch
//! halfway: either the attempt is cancelled and its process never starts, or
//! its process exists and the Close stops its session by id. A cancel that
//! comes before the door has its admission leaves a tombstone, and the late
//! admission cannot revive it.

use super::table::Table;
use crate::domain::wire::ChoiceFault;
use keepdeck_lifecycle_api::{AttemptId, SessionId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    Admitted,
    Preparing,
    Cancelling,
    /// In the table but still waiting for its screen.
    Exists(SessionId),
    /// The sessions machine takes stops by id from here.
    Registered,
    Cancelled,
}

/// Why the door did not start the process.
#[derive(Debug, PartialEq, Eq)]
pub enum NotStarted {
    /// A Close cancelled the attempt first.
    Cancelled,
    /// This attempt already started its process: one admission, one launch.
    AlreadyStarted,
    /// The start itself failed.
    Failed(String),
    /// The plan does not carry the model that was asked for.
    ChoiceNotCarried(ChoiceFault),
    /// A Pane session had no screen to open: its process was stopped.
    NoScreen,
    /// The process started but cleanup could not confirm its exit. The
    /// session is reported through the watcher and still holds its slot.
    Unconfirmed(SessionId),
}

#[derive(Default)]
pub struct Boundary {
    table: Weak<Table>,
    records: Mutex<HashMap<AttemptId, Arc<Mutex<Attempt>>>>,
}

impl Boundary {
    pub(super) fn for_table(table: &Arc<Table>) -> Self {
        Self { table: Arc::downgrade(table), ..Self::default() }
    }

    /// The screen is ready. A cancel during setup has already stopped
    /// that process and still needs its eventual registration or failure.
    pub(super) fn registering(&self, attempt: AttemptId, id: SessionId) -> bool {
        let record = self.record(attempt);
        let mut state = record.lock().expect("attempt");
        if *state != Attempt::Exists(id) {
            return false;
        }
        *state = Attempt::Registered;
        true
    }

    fn record(&self, attempt: AttemptId) -> Arc<Mutex<Attempt>> {
        self.records
            .lock()
            .expect("boundary")
            .entry(attempt)
            .or_insert_with(|| Arc::new(Mutex::new(Attempt::Admitted)))
            .clone()
    }

    /// Taken once per attempt, by whoever launches it and before anything
    /// is prepared: from here a helper can already own the worktree. A Close
    /// waits for either registration or NotStarted, including the last
    /// helper's reap.
    pub fn claim(&self, attempt: AttemptId) -> Result<(), NotStarted> {
        let record = self.record(attempt);
        let mut state = record.lock().expect("attempt");
        match *state {
            Attempt::Admitted => {
                *state = Attempt::Preparing;
                Ok(())
            }
            Attempt::Preparing | Attempt::Exists(_) | Attempt::Registered => Err(NotStarted::AlreadyStarted),
            Attempt::Cancelled | Attempt::Cancelling => Err(NotStarted::Cancelled),
        }
    }

    /// A cancelled launch must not start a helper. The final cross
    /// checks again after any time spent waiting for that helper.
    pub fn check(&self, attempt: AttemptId) -> Result<(), NotStarted> {
        match *self.record(attempt).lock().expect("attempt") {
            Attempt::Cancelled | Attempt::Cancelling => Err(NotStarted::Cancelled),
            Attempt::Exists(_) | Attempt::Registered => Err(NotStarted::AlreadyStarted),
            Attempt::Admitted | Attempt::Preparing => Ok(()),
        }
    }

    /// Cross the boundary: under the attempt's lock, `start` the process and
    /// hand it over — unless the attempt was cancelled. Only an admitted
    /// attempt enters the OS spawn.
    pub fn cross(
        &self,
        attempt: AttemptId,
        start: impl FnOnce() -> Result<SessionId, String>,
    ) -> Result<SessionId, NotStarted> {
        let record = self.record(attempt);
        let mut state = record.lock().expect("attempt");
        match *state {
            Attempt::Cancelled | Attempt::Cancelling => Err(NotStarted::Cancelled),
            Attempt::Exists(_) | Attempt::Registered => Err(NotStarted::AlreadyStarted),
            Attempt::Admitted | Attempt::Preparing => {
                // A failed worker may already have spawned its child. Keep
                // the attempt claimed while the owner reconciles its handle,
                // and never poison the lock needed by a concurrent cancel.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(start));
                let session = match result {
                    Ok(result) => result.map_err(NotStarted::Failed)?,
                    Err(panic) => {
                        *state = Attempt::Cancelling;
                        drop(state);
                        std::panic::resume_unwind(panic);
                    }
                };
                *state = Attempt::Exists(session);
                Ok(session)
            }
        }
    }

    /// Return all attempts that can own a process. The lifecycle waits
    /// for registration or NotStarted before cleaning their directory.
    pub fn cancel(&self, attempts: &[AttemptId]) -> Vec<AttemptId> {
        let mut started = Vec::new();
        for &attempt in attempts {
            let record = self.record(attempt);
            let mut state = record.lock().expect("attempt");
            match *state {
                Attempt::Admitted => *state = Attempt::Cancelled,
                Attempt::Preparing | Attempt::Cancelling => {
                    *state = Attempt::Cancelling;
                    started.push(attempt);
                }
                Attempt::Exists(id) => {
                    // There is no row to stop yet. Screen setup may be
                    // blocked, so stop the exact unpublished child now.
                    *state = Attempt::Cancelling;
                    if let Some(session) = self.table.upgrade().and_then(|table| table.get(id)) {
                        session.force_stop();
                    }
                    started.push(attempt);
                }
                Attempt::Registered => started.push(attempt),
                Attempt::Cancelled => {}
            }
        }
        started
    }

    #[cfg(test)]
    pub fn state(&self, attempt: AttemptId) -> Option<Attempt> {
        self.records
            .lock()
            .unwrap()
            .get(&attempt)
            .map(|record| *record.lock().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn a_cancel_before_the_admission_leaves_a_tombstone_a_late_admission_cannot_revive() {
        let boundary = Boundary::default();
        assert_eq!(boundary.cancel(&[AttemptId(1)]), Vec::<AttemptId>::new());
        assert_eq!(boundary.state(AttemptId(1)), Some(Attempt::Cancelled));
        let started = boundary.cross(AttemptId(1), || panic!("a cancelled attempt never starts"));
        assert_eq!(started, Err(NotStarted::Cancelled));
    }

    #[test]
    fn only_an_admitted_attempt_enters_the_spawn_and_only_once() {
        let boundary = Boundary::default();
        assert_eq!(
            boundary.cross(AttemptId(2), || Ok(SessionId(7))),
            Ok(SessionId(7))
        );
        assert_eq!(
            boundary.cross(AttemptId(2), || panic!("a second launch")),
            Err(NotStarted::AlreadyStarted)
        );
        assert_eq!(
            boundary.cancel(&[AttemptId(2)]),
            [AttemptId(2)],
            "its process exists: stopped by id"
        );
    }

    #[test]
    fn only_the_crossed_session_can_register_and_cancellation_wins_until_then() {
        let boundary = Boundary::default();
        for n in [5, 6] {
            boundary.cross(AttemptId(n), || Ok(SessionId(n))).unwrap();
        }
        assert!(!boundary.registering(AttemptId(5), SessionId(6)));
        assert!(boundary.registering(AttemptId(5), SessionId(5)));
        let both = [AttemptId(5), AttemptId(6)];
        assert_eq!(boundary.cancel(&both), both);
        assert_eq!(boundary.cancel(&both), both);
        assert_eq!(boundary.state(AttemptId(5)), Some(Attempt::Registered));
        assert!(!boundary.registering(AttemptId(6), SessionId(6)));
        assert_eq!(boundary.cross(AttemptId(6), || panic!("duplicate")), Err(NotStarted::Cancelled));
    }

    #[test]
    fn a_failed_start_leaves_the_attempt_admitted_and_says_why() {
        let boundary = Boundary::default();
        assert_eq!(
            boundary.cross(AttemptId(3), || Err("no such program".into())),
            Err(NotStarted::Failed("no such program".into()))
        );
        assert_eq!(boundary.state(AttemptId(3)), Some(Attempt::Admitted));
    }

    #[test]
    fn a_worker_unwinding_inside_the_boundary_keeps_the_attempt_claimed() {
        let boundary = Boundary::default();
        let attempt = AttemptId(8);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            boundary.cross(attempt, || panic!("worker lost after spawn"))
        }));
        assert!(failed.is_err());
        assert_eq!(boundary.cancel(&[attempt]), [attempt]);
        assert_eq!(boundary.check(attempt), Err(NotStarted::Cancelled));
    }

    #[test]
    fn a_cancel_during_the_spawn_waits_for_the_lock_and_sees_the_process() {
        let boundary = Arc::new(Boundary::default());
        let (entered, spawned) = (mpsc::channel(), mpsc::channel::<()>());
        let door = {
            let boundary = boundary.clone();
            let (tell, wait) = (entered.0, spawned.1);
            thread::spawn(move || {
                boundary.cross(AttemptId(4), || {
                    tell.send(()).unwrap();
                    // Under the lock, in the middle of the OS spawn.
                    wait.recv().unwrap();
                    Ok(SessionId(9))
                })
            })
        };
        entered.1.recv().unwrap();
        let cancel = {
            let boundary = boundary.clone();
            thread::spawn(move || boundary.cancel(&[AttemptId(4)]))
        };
        thread::sleep(Duration::from_millis(50));
        assert!(
            !cancel.is_finished(),
            "the cancel waits for the spawn's lock"
        );
        spawned.0.send(()).unwrap();
        assert_eq!(door.join().unwrap(), Ok(SessionId(9)));
        assert_eq!(
            cancel.join().unwrap(),
            [AttemptId(4)],
            "and finds the process existing"
        );
    }
}
