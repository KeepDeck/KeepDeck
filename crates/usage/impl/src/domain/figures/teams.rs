//! Which team's usage a row is, as its readers tell teams apart: always
//! inside one workspace.
//!
//! - A RECORDED TEAM IS ITS ID, and called as in its newest row: two of one
//!   name are two, and a renamed one is one.
//! - A TEAM FILLED IN LATER HAS ONLY A NAME. It is the recorded team that has
//!   the name now, when there is exactly one; else a team of its own.
//! - THE WHOLE LEDGER IS ASKED, whatever time is looked at, so that a row's
//!   team does not change with the period.
//!
//! Known, and shown so: a team renamed after old usage was filled in under
//! its former name is two.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::sums::Entry;
use crate::domain::model::TeamPlace;
use crate::domain::places::Identity;

/// What a row says of its team.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Team {
    /// `name` is the one it had then.
    Recorded { id: String, name: String },
    /// Taken over from what the deck still knew.
    Filled { name: String },
    /// It was on none.
    None,
    /// It was booked before teams were, and nobody knows.
    Unknown,
}

impl Team {
    pub fn of(place: Option<&TeamPlace>) -> Team {
        match place {
            None => Team::Unknown,
            Some(TeamPlace::None) => Team::None,
            Some(TeamPlace::Member { name, inferred: Some(_), .. }) => Team::Filled { name: name.clone() },
            Some(TeamPlace::Member { id, name, inferred: None, .. }) => Team::Recorded { id: id.clone(), name: name.clone() },
        }
    }

    pub fn is_inferred(&self) -> bool {
        matches!(self, Team::Filled { .. })
    }

    pub fn name(&self) -> Option<&str> {
        match self {
            Team::Recorded { name, .. } | Team::Filled { name } => Some(name),
            Team::None | Team::Unknown => None,
        }
    }

    pub fn key(&self) -> TeamKey {
        match self {
            Team::Recorded { id, .. } => TeamKey::Recorded { id: id.clone() },
            Team::Filled { name } => TeamKey::Filled { name: name.clone() },
            Team::None => TeamKey::None,
            Team::Unknown => TeamKey::Unknown,
        }
    }
}

/// What tells a team from every other of its workspace.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "TeamIdentity")]
pub enum TeamKey {
    Recorded { id: String },
    Filled { name: String },
    None,
    Unknown,
}

/// How it is known that usage was a team's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "TeamProvenance")]
pub enum Provenance {
    Recorded,
    Inferred,
    /// Some of it so and some so.
    Mixed,
}

/// The teams of a whole ledger.
pub struct Teams<'a> {
    /// By workspace and id, what the newest row says of it.
    recorded: BTreeMap<(&'a Identity, &'a str), &'a Team>,
    /// By workspace and the name it has now; none when several have it.
    named: BTreeMap<(&'a Identity, &'a str), Option<&'a Team>>,
    /// When each was used first and last.
    used: BTreeMap<(&'a Identity, &'a Team), (i64, i64)>,
}

impl<'a> Teams<'a> {
    pub fn of(rows: &'a [Entry]) -> Teams<'a> {
        let mut newest: BTreeMap<(&Identity, &str), (i64, &Team)> = BTreeMap::new();
        for row in rows {
            if let Team::Recorded { id, .. } = &row.pane.team {
                // Of two at one instant the later by name.
                let held = newest.entry((&row.workspace, id)).or_insert((row.at, &row.pane.team));
                *held = (*held).max((row.at, &row.pane.team));
            }
        }
        let recorded: BTreeMap<_, _> = newest.into_iter().map(|(key, (_, team))| (key, team)).collect();
        let mut named = BTreeMap::new();
        for ((workspace, _), team) in &recorded {
            if let Some(name) = team.name() {
                named.entry((*workspace, name)).and_modify(|held| *held = None).or_insert(Some(*team));
            }
        }
        let teams = Teams { recorded, named, used: BTreeMap::new() };
        let mut used = BTreeMap::new();
        for row in rows {
            let held = used.entry((&*row.workspace, teams.team(row))).or_insert((row.at, row.at));
            *held = (held.0.min(row.at), held.1.max(row.at));
        }
        Teams { used, ..teams }
    }

    /// The team of `row`, the same for every row of one team.
    pub fn team(&self, row: &'a Entry) -> &'a Team {
        let (workspace, team) = (&*row.workspace, &row.pane.team);
        let known = match team {
            Team::Recorded { id, .. } => self.recorded.get(&(workspace, id.as_str())).copied(),
            Team::Filled { name } => self.named.get(&(workspace, name.as_str())).copied().flatten(),
            Team::None | Team::Unknown => None,
        };
        known.unwrap_or(team)
    }

    /// When a team, as [`Teams::team`] gives it, was used first and last.
    pub fn used(&self, workspace: &'a Identity, team: &'a Team) -> Option<(i64, i64)> {
        self.used.get(&(workspace, team)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::{entry, in_pane, tokens, workspace};
    use super::*;
    use crate::domain::model::InferredBy;

    fn recorded(id: &str, name: &str) -> Team {
        Team::Recorded { id: id.into(), name: name.into() }
    }

    fn filled(name: &str) -> Team {
        Team::Filled { name: name.into() }
    }

    fn row(at: i64, team: Team) -> Entry {
        in_pane("", team, entry(at, "s", tokens(1.0, 0.0, 0.0, 0.0)))
    }

    /// The team each row is found to be of, in the rows' order.
    fn told(rows: &[Entry]) -> Vec<Team> {
        let teams = Teams::of(rows);
        rows.iter().map(|row| teams.team(row).clone()).collect()
    }

    #[test]
    fn a_row_says_of_its_team_what_was_stored() {
        let member = |inferred| TeamPlace::Member { id: "team-1".into(), name: "Core".into(), role: "lead".into(), inferred };
        assert_eq!(Team::of(None), Team::Unknown);
        assert_eq!(Team::of(Some(&TeamPlace::None)), Team::None);
        assert_eq!(Team::of(Some(&member(None))), recorded("team-1", "Core"));
        for by in [InferredBy::Journal, InferredBy::Branch] {
            assert_eq!(Team::of(Some(&member(Some(by)))), filled("Core"));
        }
    }

    #[test]
    fn a_renamed_team_is_one_under_the_name_it_has_now() {
        let mut rows = [row(1, recorded("t", "Old")), row(3, recorded("t", "New")), row(2, recorded("t", "Between")), row(4, filled("New")), row(5, filled("Old"))];
        for _ in 0..rows.len() {
            rows.rotate_left(1);
            let mut told = told(&rows);
            told.sort();
            let new = recorded("t", "New");
            assert_eq!(told, [new.clone(), new.clone(), new.clone(), new, filled("Old")], "a former name finds nobody");
        }
    }

    #[test]
    fn a_name_filled_in_later_is_the_recorded_team_that_alone_has_it() {
        let one = [row(1, filled("Core")), row(2, recorded("a", "Core"))];
        assert_eq!(told(&one), [recorded("a", "Core"), recorded("a", "Core")]);
        let two = [row(1, filled("Core")), row(2, recorded("a", "Core")), row(3, recorded("b", "Core"))];
        assert_eq!(told(&two), [filled("Core"), recorded("a", "Core"), recorded("b", "Core")], "nobody knows which");
        let once_two = [row(1, filled("Core")), row(2, recorded("a", "Core")), row(3, recorded("b", "Core")), row(4, recorded("b", "Other"))];
        assert_eq!(told(&once_two)[0], recorded("a", "Core"), "the name it has now counts");
        assert_eq!(told(&[row(1, filled("Core"))]), [filled("Core")]);
    }

    #[test]
    fn a_team_is_one_only_inside_its_workspace() {
        let rows = [row(1, filled("Core")), workspace("ws-b", row(2, recorded("a", "Core"))), workspace("ws-b", row(3, Team::None)), row(4, Team::None)];
        assert_eq!(told(&rows)[0], filled("Core"));
        let teams = Teams::of(&rows);
        assert_eq!(teams.used(&rows[2].workspace, teams.team(&rows[2])), Some((3, 3)));
        assert_eq!(teams.used(&rows[3].workspace, teams.team(&rows[3])), Some((4, 4)));
    }

    #[test]
    fn a_team_was_used_from_the_first_of_all_its_rows_to_the_last() {
        let rows = [row(5, recorded("a", "Core")), row(1, filled("Core")), row(9, recorded("a", "Core")), row(20, Team::Unknown)];
        let teams = Teams::of(&rows);
        assert_eq!(teams.used(&rows[1].workspace, teams.team(&rows[1])), Some((1, 9)));
    }
}
