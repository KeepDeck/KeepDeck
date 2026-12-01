//! What the base needs from the app (§7): the root's claim, which reads the
//! lifecycle's lock line, and the lifecycle's fence at a write. Both are the
//! app's to implement; the base names them and nothing else of the app.

use std::path::Path;

use serde::Serialize;
use ts_rs::TS;

/// The exclusive claim on the store's root, held as long as what `claim`
/// answers lives.
pub trait Claim: Send + Sync + 'static {
    fn claim(&self, root: &Path) -> Result<Claimed, ClaimRefusal>;
}

/// A claim held: dropping it lets the root go.
pub type Claimed = Box<dyn Send + Sync>;

/// Which step of a claim failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum ClaimStep {
    MakeRoot,
    OpenLock,
    Lock,
}

/// Why the root was not claimed: another process holds it — a refusal the
/// person can act on — or a step failed, the world's words as data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum ClaimRefusal {
    Held,
    Failed { step: ClaimStep, detail: String },
}

/// The lifecycle's word at a write's commit: whether what it is for is
/// still there — the workspace of the board it writes, and `team`, when
/// asked about a task of that team on it. Asked under the store's lock, the
/// one a workspace's delete takes — a write already in lands before the
/// delete and goes with it.
pub trait Fence: Send + Sync + 'static {
    fn admits(&self, workspace: &str, team: Option<&str>) -> bool;
}
