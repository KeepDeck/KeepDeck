//! What a test of a session cannot bring about through the tools, or not
//! without reading Git for each key.
use super::*;

/// The session of the only agent, also after it has lost its seat.
pub(in crate::discussions) struct Session(Arc<Lease>);

impl Session {
    pub(in crate::discussions) fn of(owner: &Owner) -> Self {
        let registry = owner.registry.lock().unwrap();
        Self(registry.leases.values().next().unwrap().clone())
    }

    /// Other comparisons take the place of `key`. Its changed files stay.
    pub(in crate::discussions) fn crowd_out(&self, key: &str) {
        // Looks without `find`, which would make the key the latest one.
        let known = || {
            let entries = self.0.comparisons.entries.lock().unwrap();
            let entry = entries.iter().find(|(k, ..)| k == key);
            entry.map(|(_, [size], value)| (*size, value.clone()))
        };
        while let Some((size, value)) = known() {
            let other = uuid::Uuid::new_v4().to_string();
            self.0.comparisons.keep(other, size, value).unwrap();
        }
    }

    /// From here on no comparison can be listed, from memory or by Git.
    pub(in crate::discussions) fn list_no_more(&self) {
        self.0.shelf.close();
    }

    pub(in crate::discussions) fn lists_no_more(&self) -> bool {
        use keepdeck_git::compare::range::Error;
        let list = self
            .0
            .shelf
            .read([0; 32], &|| false, || Err(Error::Unavailable));
        list.err() == Some(Error::Stale)
    }
}
