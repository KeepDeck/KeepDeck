//! A history resume keeps the binding's start even when the team moved.
//! The picker supplies only the requested path. The journal owner reads
//! the key again at the door, then compares it inside the AddPane write.
use super::{migration::RecordedStart, State};
use crate::domain::dir::Dir;
use crate::domain::ids::{TeamId, WorkspaceId};
use crate::domain::model::{Refusal, SessionKey};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct ResumeRead {
    pub workspace: WorkspaceId,
    pub instance: String,
    pub cwd: String,
    pub records: Vec<RecordedStart>,
    pub supports_resume: bool,
    pub busy_outside: bool,
    pub dir_present: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct ResumeStart {
    pub instance: String,
    pub cwd: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub branch: Option<String>,
    /// None for a session known only to the agent's index.
    pub binding: Option<RecordedStart>,
}

impl State {
    pub(super) fn resume_start(
        &self,
        workspace: &WorkspaceId,
        team: &TeamId,
        source: &SessionKey,
        read: &ResumeRead,
    ) -> Result<ResumeStart, Refusal> {
        let facts = self.starts.facts.as_ref().ok_or(Refusal::Busy)?;
        if self.page != self.facts_page || read.workspace != *workspace || read.instance.is_empty()
            || facts.workspaces.get(workspace).is_none_or(|ws| ws.instance != read.instance)
        {
            return Err(Refusal::WorkspaceChanged);
        }
        if !read.supports_resume {
            return Err(Refusal::AgentUnavailable);
        }
        if read.busy_outside || facts.panes.values().any(|pane| pane.conversation.as_ref() == Some(source)) {
            return Err(Refusal::Busy);
        }
        if !read.dir_present || !read.cwd.starts_with('/') || read.cwd.trim() != read.cwd {
            return Err(Refusal::FolderUnavailable { path: read.cwd.clone() });
        }
        let target = self.world.team_cwd(team).ok_or(Refusal::Provisioning)?;
        let requested = Dir::new(&read.cwd);
        // A stale selection must never pick up another start, even if the
        // old path happens to match the team's current target.
        let binding = match read.records.as_slice() {
            [] => None,
            [row] if row.agent == source.agent && row.session_id == source.session
                && row.cwd.trim() == row.cwd && Dir::new(&row.cwd) == requested => Some(row),
            _ => return Err(Refusal::Changed),
        };
        if target != requested && (self.usage.unknown() || !binding.is_some_and(|row| {
            row.team_id.as_ref() == Some(team) && row.bound_at.as_ref().is_some_and(|at| !at.is_empty())
                && !self.usage.disputed(workspace, source, row)
        })) {
            return Err(Refusal::Changed);
        }
        Ok(ResumeStart {
            instance: read.instance.clone(),
            cwd: binding.map_or(&read.cwd, |row| &row.cwd).clone(),
            branch: binding.and_then(|row| row.branch.clone()),
            binding: binding.cloned(),
        })
    }
}
