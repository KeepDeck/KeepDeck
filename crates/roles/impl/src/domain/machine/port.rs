//! What the catalog needs from the world, in its own words: the machine asks
//! for each as an effect, its handler carries the effect out through these
//! ports, and an implementation says what happened — a failure as its
//! detail, which travels as data and decides nothing.
//!
//! Every call blocks until it has answered; the handler runs it off the
//! machine's task.

use crate::domain::catalog::Fingerprint;
use crate::domain::file::RoleFile;

/// The role folder: one file per stored role.
pub trait RoleFolder: Send + Sync + 'static {
    /// Every role file, by the id its name carries. A folder not made yet
    /// holds none.
    fn read(&self) -> Result<Vec<RoleFile>, String>;
    /// Put `content` down as the file of `id`, whole or not at all.
    fn put(&self, id: &str, content: &str) -> Result<(), String>;
    /// Remove the file of `id`; one already gone is removed.
    fn delete(&self, id: &str) -> Result<(), String>;
}

/// Where the fingerprint of what the teams were last briefed with outlives
/// the process.
pub trait BriefedStore: Send + Sync + 'static {
    /// The fingerprint stored, or none — never stored, or not one.
    fn load(&self) -> Option<Fingerprint>;
    fn save(&self, fingerprint: &Fingerprint) -> Result<(), String>;
}
