//! A claim that holds like the app's — one at a time, counted — and a fence
//! that admits every write: what the base's tests and its users' run a real
//! temporary database with.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::{lock, Base, Claim, ClaimRefusal, Claimed, Fence};

/// One claim at a time on the root, like the kernel's lock: a second is
/// refused while the first is held.
#[derive(Default)]
pub(crate) struct Claims {
    pub taken: AtomicUsize,
    held: Mutex<bool>,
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

/// A base on a fresh temporary root, not open, with its claims to count.
pub(crate) fn base() -> (tempfile::TempDir, Base, Arc<Claims>) {
    let dir = tempfile::tempdir().unwrap();
    let claims = Arc::new(Claims::default());
    let base = Base::new(dir.path().join("tasks"), Arc::new(Claiming(Arc::clone(&claims))));
    (dir, base, claims)
}

/// The next start of the app on `base`'s root: `base` let go, which closes
/// its database once nothing else holds it, and a new one, not open yet.
pub(crate) fn reopened(base: Base, claims: &Arc<Claims>) -> Base {
    let root = base.root().to_path_buf();
    drop(base);
    Base::new(root, Arc::new(Claiming(Arc::clone(claims))))
}
