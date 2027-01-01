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

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::index::{candidates, Candidates, Change};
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

/// Keep recorded and filled usage apart. A rename can change which team
/// owns every filled row of a name, without changing any of those rows.
#[derive(Clone, Debug, Default)]
pub struct Teams {
    uses: Candidates<(Arc<Identity>, TeamKey), (i64, Team)>,
    named: Candidates<(Arc<Identity>, String), Team>,
}

impl Teams {
    pub(super) fn of<'a>(rows: impl Iterator<Item = &'a Entry>) -> Self {
        let uses = candidates(rows.map(|row| {
            let team = &row.pane.team;
            ((row.workspace.clone(), team.key()), (row.at, team.clone()))
        }));
        let named = candidates(uses.iter().filter_map(|((workspace, _), values)| {
            let ((_, team), _) = values.last()?;
            let Team::Recorded { name, .. } = team else { return None };
            Some(((workspace.clone(), name.clone()), team.clone()))
        }));
        Self { uses, named }
    }

    pub(super) fn change(&mut self, change: Change, row: &Entry) {
        let team = &row.pane.team;
        let key = (row.workspace.clone(), team.key());
        let recorded = matches!(team, Team::Recorded { .. });
        let previous = if recorded { self.latest(&key).cloned() } else { None };
        change.apply(&mut self.uses, key.clone(), (row.at, team.clone()));
        if recorded {
            let current = self.latest(&key).cloned();
            if previous != current {
                for (change, team) in [(Change::Remove, previous), (Change::Add, current)] {
                    if let Some(team) = team {
                        if let Team::Recorded { name, .. } = &team {
                            change.apply(&mut self.named, (row.workspace.clone(), name.clone()), team);
                        }
                    }
                }
            }
        }
    }

    fn latest(&self, key: &(Arc<Identity>, TeamKey)) -> Option<&Team> {
        // Of two at one instant the later by name.
        let ((_, team), _) = self.uses.get(key)?.last()?;
        Some(team)
    }

    fn unique(&self, workspace: &Arc<Identity>, name: &str) -> Option<&Team> {
        let named = self.named.get(&(workspace.clone(), name.to_owned()))?;
        if named.size() != 1 {
            return None;
        }
        named.first().map(|(team, _)| team)
    }

    /// The team of `row`, the same for every row of one team.
    pub fn team<'a>(&'a self, row: &'a Entry) -> &'a Team {
        let team = &row.pane.team;
        let known = match team {
            Team::Recorded { .. } => self.latest(&(row.workspace.clone(), team.key())),
            Team::Filled { name } => self.unique(&row.workspace, name),
            Team::None | Team::Unknown => None,
        };
        known.unwrap_or(team)
    }

    /// When a team, as [`Teams::team`] gives it, was used first and last.
    pub fn used(&self, workspace: &Identity, team: &Team) -> Option<(i64, i64)> {
        let workspace = Arc::new(workspace.clone());
        let span = |key| {
            let uses = self.uses.get(&(workspace.clone(), key))?;
            let ((first, _), _) = uses.first()?;
            let ((last, _), _) = uses.last()?;
            Some((*first, *last))
        };
        let (first, last) = span(team.key())?;
        if let Team::Recorded { name, .. } = team {
            if self.unique(&workspace, name) == Some(team) {
                if let Some((from, to)) = span(TeamKey::Filled { name: name.clone() }) {
                    return Some((first.min(from), last.max(to)));
                }
            }
        }
        Some((first, last))
    }
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::{entry, in_pane, tokens, workspace};
    use super::*;
    use crate::domain::model::InferredBy;

    fn teams(rows: &[Entry]) -> Teams {
        let mut teams = Teams::default();
        for row in rows {
            teams.change(Change::Add, row);
        }
        teams
    }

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
        let teams = teams(rows);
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
        let teams = teams(&rows);
        assert_eq!(teams.used(&rows[2].workspace, teams.team(&rows[2])), Some((3, 3)));
        assert_eq!(teams.used(&rows[3].workspace, teams.team(&rows[3])), Some((4, 4)));
    }

    #[test]
    fn a_team_was_used_from_the_first_of_all_its_rows_to_the_last() {
        let rows = [row(5, recorded("a", "Core")), row(1, filled("Core")), row(9, recorded("a", "Core")), row(20, Team::Unknown)];
        let teams = teams(&rows);
        assert_eq!(teams.used(&rows[1].workspace, teams.team(&rows[1])), Some((1, 9)));
    }
}
