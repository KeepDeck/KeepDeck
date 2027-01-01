#![doc = include_str!("../README.md")]

pub mod worktree;

use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

/// Terminal ids are reserved in increasing order across a single host
/// launch. They have no meaning in the next launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/", type = "number")]
pub struct SessionId(pub u64);

/// A pane, `pane-N` on the deck. The host draws N at random, twelve digits
/// long, so an id somebody still holds names no later pane, in this launch or
/// another. It says nothing of the order panes came in: the deck does. Panes
/// made by earlier builds were counted from 1, and keep their numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, TS)]
#[ts(export, export_to = "lifecycle/", type = "string")]
pub struct PaneId(pub u64);

const PANE_PREFIX: &str = "pane-";

impl fmt::Display for PaneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PANE_PREFIX}{}", self.0)
    }
}

impl Serialize for PaneId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PaneId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        PaneId::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("not a pane id: {text:?}")))
    }
}

impl PaneId {
    /// The pane a deck id names, or `None` for anything that is not `pane-N`.
    pub fn parse(text: &str) -> Option<PaneId> {
        let digits = text.strip_prefix(PANE_PREFIX)?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok().map(PaneId)
    }
}

/// An admitted launch attempt — what the spawn door's start boundary keys on,
/// and the id a session carries back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/", type = "number")]
pub struct AttemptId(pub u64);

/// `team-` and a random token; older decks hold `team-N`, which stays valid.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct TeamId(pub String);

/// `ws-` and a random token; older decks hold `ws-N`, which stays valid.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct WorkspaceId(pub String);

/// Lossless on the wire, including on volumes without birth times.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct LinkedKey {
    pub checkout: String,
    pub admin: String,
}

/// Current local directories. A generation identifies one uninterrupted
/// attachment within a host launch. A reader can miss intermediate states
/// without confusing a later attachment to the same path for the first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRoots(pub std::sync::Arc<std::collections::BTreeMap<WorkspaceId, std::sync::Arc<LiveWorkspace>>>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveWorkspace {
    pub instance: String,
    /// The project's own stay on the page. It names no directory: a project
    /// may have none.
    pub assigned_at: u64,
    pub generation: u64,
    /// Every confirmed project folder by its id. Their order says nothing.
    pub folders: std::collections::BTreeMap<String, LiveDirectory>,
    pub teams: std::collections::BTreeMap<TeamId, LiveDirectory>,
    /// Separate from folder and team access. Only explicit Git selections
    /// may use these verified project bindings.
    #[serde(default)]
    pub git_folders: std::collections::BTreeMap<String, LiveGitFolder>,
    /// Folders no repository was recorded for. One found there now has
    /// nothing to contradict.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub unproven: std::collections::BTreeSet<String>,
    /// Directories where a local pane still is although neither a project
    /// folder nor a team's target is there, keyed by path. One generation
    /// lasts until the last such pane leaves. Git does not read these.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub starts: std::collections::BTreeMap<String, LiveDirectory>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveGitFolder {
    pub directory: LiveDirectory,
    pub identity: String,
    pub root: String,
    pub common: String,
    pub common_identity: String,
}

impl LiveWorkspace {
    /// The directory a request names. One that names neither a team nor a
    /// folder has none: the project does not answer for it.
    pub fn git_directory(&self, team: Option<&TeamId>, folder_id: Option<&str>) -> Option<&LiveDirectory> {
        match (team, folder_id) {
            (Some(team), None) => self.teams.get(team),
            (None, Some(id)) => self.linked_source(id),
            (None, None) | (Some(_), Some(_)) => None,
        }
    }

    /// The project folder a linked checkout is reached through. Says nothing
    /// of the checkout itself: its registration is proved on disk.
    pub fn linked_source(&self, folder_id: &str) -> Option<&LiveDirectory> {
        match self.git_folders.get(folder_id) {
            Some(folder) => Some(&folder.directory),
            None => self.folders.get(folder_id).filter(|_| self.unproven.contains(folder_id)),
        }
    }
}

/// Confirmed project folders for the plugin contract, including those of
/// archived projects. This view grants no team roots.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRoots(pub std::sync::Arc<std::collections::BTreeMap<WorkspaceId, PluginWorkspace>>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginWorkspace {
    pub instance: String,
    pub folders: std::collections::BTreeMap<String, LiveDirectory>,
}

/// Short local branch names a native writer may change or check out.
/// Moving HEAD to another ref must not invalidate a team's attachment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchClaim {
    pub names: Vec<String>,
    pub changes_attachment: bool,
    /// Move only the current HEAD's tip without changing the attachment.
    /// A named tip must still match the selected team's exact branch.
    #[serde(default)]
    pub updates_tip: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveDirectory {
    pub cwd: String,
    pub assigned_at: u64,
    pub generation: u64,
}

/// The model a pane's agent is started with, and how hard it is to think:
/// the agent's own names for both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct ModelChoice {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effort: Option<String>,
}

/// How the deck loaded, as TS says at the handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Load {
    /// Loaded, or there was none: normal running and reconciliation.
    Loaded,
    /// It was damaged and put aside, and work began on an empty deck: work
    /// goes on, but nothing is removed — by an operation or by absence —
    /// until a deck loads normally.
    Quarantined,
    /// Written by a newer build: KeepDeck only shows.
    Newer,
    /// Reading it failed for now: only shows.
    ReadFailed,
    /// Putting a damaged deck aside failed: only shows.
    QuarantineFailed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_id_reads_and_writes_as_the_deck_spells_it() {
        assert_eq!(PaneId(12).to_string(), "pane-12");
        assert_eq!(PaneId::parse("pane-12"), Some(PaneId(12)));
        assert_eq!(serde_json::to_string(&PaneId(3)).unwrap(), "\"pane-3\"");
        assert_eq!(
            serde_json::from_str::<PaneId>("\"pane-3\"").unwrap(),
            PaneId(3)
        );
    }

    #[test]
    fn anything_but_pane_and_digits_is_not_a_pane_id() {
        for text in [
            "pane-", "pane-1a", "pane--1", "Pane-1", "p1", "pane- 1", "pane-+1",
        ] {
            assert_eq!(PaneId::parse(text), None, "{text:?}");
        }
        assert!(serde_json::from_str::<PaneId>("\"team-1\"").is_err());
    }

    #[test]
    fn a_team_id_reads_and_writes_as_the_deck_spells_it() {
        for text in ["team-c920ca32", "team-3"] {
            let wire = format!("\"{text}\"");
            let team: TeamId = serde_json::from_str(&wire)
                .unwrap_or_else(|error| panic!("{wire} is not read as a team: {error}"));
            assert_eq!(serde_json::to_string(&team).unwrap(), wire);
        }
    }
}
