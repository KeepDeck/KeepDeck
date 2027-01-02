//! What the lifecycle needs from the world beyond its own journal: git, the
//! stores, the sessions machine and the spawn door's start boundary. The
//! machine asks for each as an effect; its handler carries the effect out
//! through this port, and the app implements it — every door reaches another
//! feature.

use super::dir::Dir;
use super::ids::AttemptId;
use super::journal::{Birth, CreationPlan, Ticket};
use super::machine::Clean;
pub use keepdeck_lifecycle_api::LinkedKey;
use keepdeck_lifecycle_api::SessionId;

/// The native diagnostic stays with the log. Project close keeps only
/// the typed reason with its retryable step.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CleanError {
    pub reason: super::journal::CloseGitReason,
    pub detail: String,
}

impl From<String> for CleanError {
    fn from(detail: String) -> Self {
        Self { reason: super::journal::CloseGitReason::Unknown, detail }
    }
}

impl From<&str> for CleanError {
    fn from(detail: &str) -> Self { detail.to_owned().into() }
}

/// A refusal precedes the add. Once Git may have changed the repository,
/// even an error cannot authorize rollback or another attempt.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum CreateError {
    Refused(String),
    Uncertain { issue: super::journal::CreationIssue, reason: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ProbeFailure {
    Taken,
    Unavailable,
}

pub type Probe = Result<Box<CreationPlan>, ProbeFailure>;
pub type Created = Result<Box<Birth>, CreateError>;

/// Immutable once dispatched. Permissions are independent of these holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Protection {
    pub paths: Vec<Dir>,
    pub bases: Vec<Dir>,
    pub repositories: Vec<Dir>,
}

/// The displayed registration and the decision made for it. Each step
/// takes a fresh snapshot of the locations it must leave alone.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UnheldTarget {
    pub repo: Dir,
    pub common: Option<Dir>,
    pub path: Dir,
    pub selection: String,
    pub tag: Option<String>,
    pub discard: bool,
    pub protected: Protection,
}

/// Selection in picker order and the other roots whose registrations and
/// worktree bases must be compared with the new folders.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FolderCheck {
    pub paths: Vec<Dir>,
    pub known: Vec<super::world::ProjectFolder>,
    pub bases: Vec<Dir>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Selected {
    pub path: Dir,
    pub resolved: Dir,
    pub key: (u64, u64),
    pub id: String,
    pub identity: Option<String>,
    pub git: Option<super::world::GitIdentity>,
    pub linked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LinkedIdentity {
    pub checkout: super::journal::Directory,
    pub admin: super::journal::Directory,
}

impl Selected {
    pub fn directory_key(&self) -> String {
        format!("{}:{}", self.key.0, self.key.1)
    }
}

impl LinkedIdentity {
    pub fn key(&self) -> LinkedKey {
        fn stamp(dir: &super::journal::Directory) -> String {
            let key = format!("{}:{}", dir.device, dir.inode);
            match dir.created {
                Some((seconds, nanos)) => format!("{key}:{seconds}:{nanos}"),
                None => key,
            }
        }
        LinkedKey { checkout: stamp(&self.checkout), admin: stamp(&self.admin) }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Observations {
    /// Physical matches for older attachments without saved identities.
    #[serde(default)]
    pub known_keys: std::collections::BTreeMap<Dir, (u64, u64)>,
    pub selected: Vec<Selected>,
    pub linked: Vec<Dir>,
    /// Only for verified registrations. A missing stamp never removes a
    /// path from the inventory.
    #[serde(default)]
    pub linked_ids: std::collections::BTreeMap<Dir, LinkedIdentity>,
    /// HEAD of each verified checkout, keyed by its canonical root.
    #[serde(default)]
    pub checkout_heads: std::collections::BTreeMap<Dir, CheckoutHead>,
    pub bases: Vec<Dir>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CheckoutHead {
    pub branch: Option<String>,
    pub head: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InspectionError {
    Busy,
    Unavailable(Dir),
}

pub type Inspection = Result<Observations, InspectionError>;

pub trait Doors: Send + Sync + 'static {
    fn inspect_project(&self, check: &FolderCheck) -> Inspection;
    /// Pin the requested directory and report any attached sources of the
    /// same linked checkout, with the requested directory last.
    fn inspect_team(&self, check: &FolderCheck, folders: &[super::world::ProjectFolder]) -> Inspection;
    fn manage_worktree(
        &self,
        ticket: &keepdeck_lifecycle_api::worktree::Ticket,
        recovering: bool,
        protected: &[Dir],
    ) -> keepdeck_lifecycle_api::worktree::StepResult;
    /// Whether anything is on disk at a candidate place: the folder, or a
    /// branch of that name in the repository.
    fn probe(&self, repo: &Dir, path: &Dir, branch: &str, base: Option<&str>) -> Probe;
    /// Create a new checkout. Never adopt one already at this path.
    fn create_worktree(&self, ticket: &Ticket, protected: &Protection) -> Created;
    fn verify_created(&self, ticket: &Ticket, protected: &Protection) -> Result<(), String>;
    /// The branches born in a checkout, from its reflog.
    fn read_branches(&self, repo: &Dir, path: &Dir) -> Result<Vec<(String, String)>, String>;
    fn clean(&self, how: &Clean) -> Result<(), CleanError>;
    /// Ask the sessions machine to stop this exact session.
    fn stop(&self, session: SessionId);
    /// Cancel admitted launches at the start boundary; answers those whose
    /// process already exists.
    fn cancel(&self, attempts: &[AttemptId]) -> Vec<AttemptId>;
}
