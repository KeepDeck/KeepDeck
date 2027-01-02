//! Physical retention of the session history when a project closes.

use super::ids::ProjectId;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What the journal decoder can establish about one stored line.
#[derive(Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum JournalCleanupLine {
    History { project: ProjectId },
    Close { project: ProjectId },
    Protected { project: Option<ProjectId> },
}

impl JournalCleanupLine {
    pub fn project(&self) -> Option<&ProjectId> {
        match self {
            Self::History { project } | Self::Close { project } => Some(project),
            Self::Protected { project } => project.as_ref(),
        }
    }
}

/// The history of a project absent from the durable deck. Its last known
/// line must confirm the close. An uninterpreted row protects the whole
/// stream because earlier context could still matter.
#[derive(Default)]
pub enum ProjectHistory {
    #[default]
    Open,
    Closed,
    Protected,
}

impl ProjectHistory {
    pub fn observe(&mut self, line: &JournalCleanupLine) {
        *self = match (&*self, line) {
            (Self::Protected, _) | (_, JournalCleanupLine::Protected { .. }) => Self::Protected,
            (_, JournalCleanupLine::Close { .. }) => Self::Closed,
            (_, JournalCleanupLine::History { .. }) => Self::Open,
        };
    }

    pub fn expired(&self) -> bool {
        matches!(self, Self::Closed)
    }
}
