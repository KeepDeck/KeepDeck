//! What the session journal's lines mean to the host: their version, the
//! upgrade of the version before, and what stays when a project closes.

use super::ids::ProjectId;
use serde::{de, Deserialize, Serialize};
use serde_json::value::RawValue;
use std::fmt;
use ts_rs::TS;

/// The version of the journal's lines. The page's codec writes them.
pub const JOURNAL_VERSION: u32 = 2;

/// A version 1 line as this build writes it: the owner and the two events that
/// name one say `project`. `None` leaves the line as it is: not one of
/// version 1's events, no owner to carry over, or nothing that can be read.
///
/// Every other field keeps its place and its bytes. A line too damaged to
/// fold still moves its owner, which is what keeps that history protected.
pub fn upgrade_line(line: &[u8]) -> Option<String> {
    let Fields(fields) = serde_json::from_slice(line).ok()?;
    // A repeated key reads as its last value, as the page reads it.
    let value = |name: &str| {
        let found = fields.iter().rev().find(|(key, _)| key == name);
        found.map(|(_, value)| value.get())
    };
    let tag = match serde_json::from_str::<String>(value("e")?).ok()?.as_str() {
        tag @ ("bound" | "sealed" | "deleted" | "ran" | "record") => tag.to_owned(),
        "wsDeleted" => "projectDeleted".to_owned(),
        "wsClosing" => "projectClosing".to_owned(),
        _ => return None,
    };
    if !value("wsId")?.starts_with('"') || value("projectId").is_some() {
        return None;
    }
    // Another number is another build's line. A version that is no number is
    // damage, and stays as damaged as it was.
    let first = match value("v").and_then(|v| serde_json::from_str::<f64>(v).ok()) {
        Some(version) if version != 1.0 => return None,
        version => version.is_some(),
    };
    let fields = fields.iter().map(|(key, value)| {
        let (key, value) = match key.as_str() {
            "e" => ("e", format!("\"{tag}\"")),
            "v" if first => ("v", JOURNAL_VERSION.to_string()),
            "wsId" => ("projectId", value.get().to_owned()),
            key => (key, value.get().to_owned()),
        };
        format!("{}:{value}", serde_json::Value::from(key))
    });
    Some(format!("{{{}}}", fields.collect::<Vec<_>>().join(",")))
}

/// An object's fields in the order and the bytes they were written in.
struct Fields<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Fields<'de> {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct InOrder;
        impl<'de> de::Visitor<'de> for InOrder {
            type Value = Fields<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }
        deserializer.deserialize_map(InOrder)
    }
}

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
