//! What a test of the keys cannot bring about through the tools without
//! reading Git for each one.
use super::*;

/// Other comparisons take the place of `key`. Its changed files stay.
pub(in crate::discussions) fn crowd_out(owner: &Owner, key: &str) {
    let lease = {
        let registry = owner.registry.lock().unwrap();
        registry.leases.values().next().unwrap().clone()
    };
    // Looks without `find`, which would make the key the latest one.
    let known = || {
        let entries = lease.comparisons.entries.lock().unwrap();
        let entry = entries.iter().find(|(k, ..)| k == key);
        entry.map(|(_, size, value)| (*size, value.clone()))
    };
    while let Some((size, value)) = known() {
        let other = uuid::Uuid::new_v4().to_string();
        lease.comparisons.keep(other, size, value).unwrap();
    }
    let pairs = lease.pairs.entries.lock().unwrap();
    assert!(pairs.iter().any(|(k, ..)| k == key));
}
