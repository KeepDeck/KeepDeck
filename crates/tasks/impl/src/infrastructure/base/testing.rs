//! A claim that holds like the app's — one at a time, counted, its letting
//! go as slow as a test asks — and a fence that admits every write: what the
//! base's tests and its users' run a real temporary database with.

use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{lock, Base, Claim, ClaimRefusal, Claimed, Fence};

/// One claim at a time on the root, like the kernel's lock: a second is
/// refused while the first is held.
#[derive(Default)]
pub(crate) struct Claims {
    pub taken: AtomicUsize,
    held: Mutex<bool>,
    /// How long letting go takes, in ms: what a database closing looks like.
    pub letting_go: AtomicU64,
}

impl Claims {
    /// Whether the root is claimed now.
    pub fn held(&self) -> bool {
        *lock(&self.held)
    }
}

struct Held(Arc<Claims>);

impl Drop for Held {
    fn drop(&mut self) {
        std::thread::sleep(Duration::from_millis(self.0.letting_go.load(Ordering::SeqCst)));
        *lock(&self.0.held) = false;
    }
}

struct Claiming(Arc<Claims>);

impl Claim for Claiming {
    fn claim(&self, _: &Path) -> Result<Claimed, ClaimRefusal> {
        let mut held = lock(&self.0.held);
        if *held {
            return Err(ClaimRefusal::Held);
        }
        *held = true;
        self.0.taken.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Held(Arc::clone(&self.0))))
    }
}

/// Admits every write.
pub(crate) struct Open;

impl Fence for Open {
    fn admits(&self, _: &str, _: Option<&str>) -> bool {
        true
    }
}

/// A base on a fresh temporary root, off, with its claims to count.
pub(crate) fn base() -> (tempfile::TempDir, Base, Arc<Claims>) {
    let dir = tempfile::tempdir().unwrap();
    let claims = Arc::new(Claims::default());
    let base = Base::new(dir.path().join("tasks"), Arc::new(Claiming(Arc::clone(&claims))));
    (dir, base, claims)
}
