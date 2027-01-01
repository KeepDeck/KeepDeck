//! What the whole ledger knows of those who used it: names and days, which
//! are the same whatever time is looked at.

use std::cmp::Ordering;
use std::sync::Arc;

use keepdeck_calendar::{Day, Zone};

use super::ask::UsedWorkspace;
use super::index::{candidates, Candidates, Change};
use super::spans::Date;
use super::state::Figures;
use super::sums::{Entry, Pane};
use super::teams::Teams;
use crate::domain::ledger::Session;
use crate::domain::places::{Identity, Workspace};

pub struct Known<'a> {
    figures: &'a Figures,
    zone: &'a Zone,
}

/// A session as its rows show it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnownSession<'a> {
    /// Where it was last.
    pub workspace: &'a Identity,
    /// The last name its pane had; none when it never had one. A pane that
    /// was not named later takes no name from it.
    pub pane: Option<&'a str>,
}

impl<'a> Known<'a> {
    pub fn of(figures: &'a Figures, zone: &'a Zone) -> Known<'a> {
        Known { figures, zone }
    }

    pub fn teams(&self) -> &'a Teams {
        &self.figures.rows.teams
    }

    pub fn session(&self, session: &Session) -> Option<KnownSession<'a>> {
        self.figures.rows.sessions.get(session)
    }

    pub fn workspace(&self, identity: &Identity) -> Option<&'a Workspace> {
        self.figures.workspaces.known().get(identity)
    }

    /// None as well when a day is past the years the calendar covers.
    pub fn used_workspace(&self, identity: &Identity) -> Option<UsedWorkspace> {
        let known = self.workspace(identity)?;
        Some(UsedWorkspace {
            identity: identity.clone(),
            name: known.name.clone(),
            folder: known.folder.clone(),
            first: self.date(known.first_used as i64)?,
            last: self.date(known.last_used as i64)?,
        })
    }

    pub fn date(&self, at: i64) -> Option<Date> {
        Day::of(at, self.zone).map(Date)
    }
}

/// Of two rows at one instant the later by name, whatever their order.
#[derive(Clone, Debug, Default)]
pub(super) struct Sessions {
    places: Candidates<Arc<Session>, (i64, Arc<Identity>)>,
    names: Candidates<Arc<Session>, (i64, PaneName)>,
}

/// Share the name with the row. The team has no bearing on the candidate.
#[derive(Clone, Debug)]
struct PaneName(Arc<Pane>);

impl Ord for PaneName {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.name.cmp(&other.0.name)
    }
}

impl PartialOrd for PaneName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for PaneName {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for PaneName {}

impl Sessions {
    pub(super) fn of<'a>(rows: impl Iterator<Item = &'a Entry> + Clone) -> Self {
        Self {
            places: candidates(rows.clone().map(|row| (row.session.clone(), (row.at, row.workspace.clone())))),
            names: candidates(rows.filter(|row| !row.pane.name.is_empty()).map(|row| (row.session.clone(), (row.at, PaneName(row.pane.clone()))))),
        }
    }

    pub(super) fn change(&mut self, change: Change, row: &Entry) {
        change.apply(&mut self.places, row.session.clone(), (row.at, row.workspace.clone()));
        if !row.pane.name.is_empty() {
            change.apply(&mut self.names, row.session.clone(), (row.at, PaneName(row.pane.clone())));
        }
    }

    fn get(&self, session: &Session) -> Option<KnownSession<'_>> {
        let ((_, workspace), _) = self.places.get(session)?.last()?;
        let pane = self.names.get(session).and_then(|names| names.last()).map(|((_, name), _)| name.0.name.as_str());
        Some(KnownSession { workspace, pane })
    }
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::{agent, entry, in_pane, tokens, workspace};
    use super::super::teams::Team;
    use super::*;

    fn sessions(rows: &[Entry]) -> Sessions {
        let mut sessions = Sessions::default();
        for row in rows {
            sessions.change(Change::Add, row);
        }
        sessions
    }

    #[test]
    fn a_session_has_the_last_name_that_is_one_and_the_workspace_it_was_in_last() {
        let row = |at, name: &str| in_pane(name, Team::Unknown, entry(at, "s", tokens(1.0, 0.0, 0.0, 0.0)));
        let session = row(0, "").session;
        let mut rows = [row(1, "First"), row(2, "Last"), workspace("ws-b", row(3, "")), agent("codex", row(9, "Another's"))];
        for _ in 0..rows.len() {
            rows.rotate_left(1);
            let sessions = sessions(&rows);
            assert_eq!(sessions.places.size(), 2);
            let told = sessions.get(&session).unwrap();
            assert_eq!(told, KnownSession { workspace: &Identity::Token { id: "ws-b".into() }, pane: Some("Last") });
        }
        assert_eq!(sessions(&[row(1, "")]).get(&session).unwrap().pane, None);
    }
}
