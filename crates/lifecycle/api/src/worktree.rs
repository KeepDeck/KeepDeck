//! Native-only requests. The UI never supplies a ticket or owns a reservation.
use super::{LinkedKey, TeamId, WorkspaceId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub workspace: WorkspaceId,
    pub team: Option<TeamId>,
    /// The project folder it is made through, for a request of no team. An
    /// entry written before it was named is only observed, never run again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    pub generation: u64,
    pub ticket: Ticket,
}

/// A registration id is process-local approval evidence. During recovery
/// the door only observes the paths and persistent directory identities.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Ticket {
    pub repo: String,
    /// The registration of `repo` when it is a linked checkout itself. An
    /// entry written before it was kept is only observed, never run again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_link: Option<LinkedKey>,
    pub path: String,
    pub branch: Option<String>,
    pub head: String,
    pub action: Action,
    pub common: (u64, u64),
    pub source: Option<(u64, u64)>,
    pub admin: Option<(u64, u64)>,
    pub parent: Option<(u64, u64)>,
    pub root: (u64, u64),
    pub registration: u64,
    pub version: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Action {
    Create { new_branch: bool },
    Detach,
    Move { id: String, path: String },
    Lock { id: String },
    Unlock { id: String },
    Remove { id: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub op: Option<u64>,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Status {
    Completed,
    Partial,
    Unknown,
}

pub type StepResult = Result<Status, Failure>;

/// Refusal before dispatch. Once Git may have changed anything, the door
/// returns a status instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ts_rs::TS)]
#[ts(rename = "WorktreeFailure", export, export_to = "lifecycle/")]
pub enum Failure {
    Busy,
    PathUnresolved,
    Dirty,
    Stale,
    Unsupported,
    Unavailable,
    Main,
    Locked,
    InvalidDestination,
    InvalidName,
    Occupied,
    Exists,
    ExternalFilter,
}
