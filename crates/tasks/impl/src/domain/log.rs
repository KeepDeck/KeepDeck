//! What a log entry says, read back: the log keeps each change as two
//! strings, and here they are the values they were written from. Pure
//! functions over the entries; nothing here is stored.

use serde::Serialize;
use ts_rs::TS;

use super::model::{LogField, LogLink, TaskField, TaskLogEntry, TaskPriority, TaskStatus, USER_NAME};

/// One log entry, read: when, who, and what changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct LogChange {
    #[ts(type = "number")]
    pub at: i64,
    pub by: LogAuthor,
    pub change: Change,
    /// The key of the task whose move put this one, its parent, in progress;
    /// none for any other change, and for one it can no longer be told of.
    #[serde(rename = "raisedBy", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub raised_by: Option<String>,
}

/// The recorded author. An older role may have no recorded team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum LogAuthor {
    Person,
    Role {
        address: String,
        #[serde(rename = "teamId", skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        team_id: Option<String>,
    },
    System,
}

/// What one entry changed, each kind named as the log names its field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum Change {
    Status { was: TaskStatus, now: TaskStatus },
    Priority { was: TaskPriority, now: TaskPriority },
    /// The team's ID, null for a task with no team.
    Team { was: Option<String>, now: Option<String> },
    /// The holder's address, null for the pool.
    Assignee { was: Option<String>, now: Option<String> },
    /// The epic's key, null for none.
    Parent { was: Option<String>, now: Option<String> },
    Title { was: String, now: String },
    Labels { was: Vec<String>, now: Vec<String> },
    /// The keys of the tasks it waits on.
    BlockedBy { was: Vec<String>, now: Vec<String> },
    Artifacts { was: Vec<String>, now: Vec<String> },
    /// The brief's versions; null for an edit of a build that kept no text.
    Body { versions: Option<BriefVersions> },
    /// The key of the task it was copied from.
    CopiedFrom { id: String },
    /// The key of the copy made of it.
    CopiedTo { id: String },
    /// The two teams' names, as they were then.
    Transferred { from: String, to: String },
    /// An entry whose values do not fit its field — an older build's words —
    /// as the log holds it.
    Unread { field: LogField, was: Option<String>, now: Option<String> },
}

/// Which version of a brief replaced which.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct BriefVersions {
    pub was: u32,
    pub now: u32,
}

impl LogAuthor {
    /// Who signs as `name`: the person signs as [`USER_NAME`] alone, and no
    /// role may take that id.
    pub fn of(name: &str, team_id: Option<&str>) -> LogAuthor {
        if name == USER_NAME {
            LogAuthor::Person
        } else {
            LogAuthor::Role { address: name.to_owned(), team_id: team_id.map(str::to_owned) }
        }
    }

    pub fn from_entry(entry: &TaskLogEntry) -> LogAuthor {
        if entry.system { LogAuthor::System } else { Self::of(&entry.from, entry.author_team_id.as_deref()) }
    }
}

impl LogChange {
    /// The entry by itself: what raised a parent the board tells
    /// ([`super::moves::log_from`]).
    pub fn of(entry: &TaskLogEntry) -> LogChange {
        let change = read(entry).unwrap_or_else(|| Change::Unread { field: entry.field, was: entry.was.clone(), now: entry.now.clone() });
        LogChange { at: entry.at, by: LogAuthor::from_entry(entry), change, raised_by: None }
    }
}

/// What `entry` changed, or nothing when its values do not fit its field.
fn read(entry: &TaskLogEntry) -> Option<Change> {
    let (was, now) = (&entry.was, &entry.now);
    Some(match entry.field {
        LogField::Field(TaskField::Status) => Change::Status { was: TaskStatus::named(was.as_deref()?)?, now: TaskStatus::named(now.as_deref()?)? },
        LogField::Field(TaskField::Priority) => Change::Priority { was: TaskPriority::named(was.as_deref()?)?, now: TaskPriority::named(now.as_deref()?)? },
        LogField::Field(TaskField::Team) => Change::Team { was: was.clone(), now: now.clone() },
        LogField::Field(TaskField::Assignee) => Change::Assignee { was: was.clone(), now: now.clone() },
        LogField::Field(TaskField::Parent) => Change::Parent { was: was.clone(), now: now.clone() },
        LogField::Field(TaskField::Title) => Change::Title { was: was.clone()?, now: now.clone()? },
        LogField::Field(TaskField::Labels) => Change::Labels { was: split(was), now: split(now) },
        LogField::Field(TaskField::BlockedBy) => Change::BlockedBy { was: split(was), now: split(now) },
        LogField::Field(TaskField::Artifacts) => Change::Artifacts { was: split(was), now: split(now) },
        LogField::Field(TaskField::Body) => Change::Body {
            versions: match (was, now) {
                (None, None) => None,
                (was, now) => Some(BriefVersions { was: version(was)?, now: version(now)? }),
            },
        },
        LogField::Link(LogLink::CopiedFrom) => Change::CopiedFrom { id: now.clone()? },
        LogField::Link(LogLink::CopiedTo) => Change::CopiedTo { id: now.clone()? },
        LogField::Link(LogLink::Transferred) => Change::Transferred { from: was.clone()?, to: now.clone()? },
    })
}

fn version(value: &Option<String>) -> Option<u32> {
    value.as_deref()?.parse().ok()
}

/// A list as one log value: its items joined by commas, or nothing for none.
/// No item holds a comma: a key and an artifact's id have none, and a label
/// may not.
pub(super) fn joined(ids: &[String]) -> Option<String> {
    (!ids.is_empty()).then(|| ids.join(","))
}

/// [`joined`], read back.
fn split(value: &Option<String>) -> Vec<String> {
    value.as_deref().map_or_else(Vec::new, |ids| ids.split(',').map(str::to_owned).collect())
}

#[cfg(test)]
mod tests;
