//! What the lifecycle needs from the world beyond its own journal: git, the
//! stores, the sessions machine and the spawn door's start boundary. The
//! machine asks for each as an effect; its handler carries the effect out
//! through this port, and the app implements it — every door reaches another
//! feature.

use super::dir::Dir;
use super::ids::AttemptId;
use super::journal::Ticket;
use super::machine::Clean;
use keepdeck_lifecycle_api::SessionId;

/// A refusal precedes the add. Once Git may have changed the repository,
/// even an error cannot authorize rollback or another attempt.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum CreateError {
    Refused(String),
    Uncertain { issue: super::journal::CreationIssue, reason: String },
}

pub trait Doors: Send + Sync + 'static {
    fn manage_worktree(
        &self,
        ticket: &keepdeck_lifecycle_api::worktree::Ticket,
        recovering: bool,
        protected: &[Dir],
    ) -> keepdeck_lifecycle_api::worktree::StepResult;
    /// Whether anything is on disk at a candidate place: the folder, or a
    /// branch of that name in the repository.
    fn probe(&self, repo: &Dir, path: &Dir, branch: &str) -> bool;
    /// Create a new checkout. Never adopt one already at this path.
    fn create_worktree(&self, ticket: &Ticket) -> Result<(), CreateError>;
    /// Whether git may remove each of these folders: a linked worktree of
    /// `repo`, not its main checkout nor an ordinary folder. When git cannot
    /// say, it may.
    fn removable(&self, repo: &Dir, paths: &[Dir]) -> Vec<bool>;
    /// The branches born in a checkout, from its reflog.
    fn read_branches(&self, repo: &Dir, path: &Dir) -> Result<Vec<(String, String)>, String>;
    fn clean(&self, how: &Clean) -> Result<(), String>;
    /// Ask the sessions machine to stop this exact session.
    fn stop(&self, session: SessionId);
    /// Cancel admitted launches at the start boundary; answers those whose
    /// process already exists.
    fn cancel(&self, attempts: &[AttemptId]) -> Vec<AttemptId>;
}
