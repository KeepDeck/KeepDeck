//! What the base needs from the app (§7): the root's claim, which reads the
//! lifecycle's lock line, and the lifecycle's fence at a write. Both are the
//! app's to implement; the base names them and nothing else of the app.

use std::path::Path;

/// The exclusive claim on the store's root, held as long as what `claim`
/// answers lives.
pub trait Claim: Send + Sync + 'static {
    fn claim(&self, root: &Path) -> Result<Claimed, ClaimRefusal>;
}

/// A claim held: dropping it lets the root go.
pub type Claimed = Box<dyn Send + Sync>;

/// Which step of a claim failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimStep {
    MakeRoot,
    OpenLock,
    Lock,
}

/// Why the root was not claimed: another process holds it — a refusal the
/// person can act on — or a step failed, the world's words as data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimRefusal {
    Held,
    Failed { step: ClaimStep, detail: String },
}

/// Who a write comes from: its workspace and, when it has them, its team
/// and pane — set by the app, never taken from the writer's own words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writer {
    pub workspace: String,
    pub team: Option<String>,
    pub pane: Option<String>,
}

impl Writer {
    /// A write on behalf of a workspace as a whole: what a board writes.
    pub fn workspace(workspace: &str) -> Writer {
        Writer { workspace: workspace.to_string(), team: None, pane: None }
    }
}

/// The lifecycle's word at a write's commit: whether what it is for is
/// still there. Asked under the store's lock, the one a workspace's delete
/// takes — a write already in lands before the delete and goes with it.
pub trait Fence: Send + Sync + 'static {
    fn admits(&self, writer: &Writer) -> bool;
}
