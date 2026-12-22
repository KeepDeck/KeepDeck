//! What the whole ledger knows of those who used it: names and days, which
//! are the same whatever time is looked at. Each is worked out when it is
//! first asked for.

use std::cell::OnceCell;
use std::collections::BTreeMap;

use keepdeck_calendar::{Day, Zone};

use super::ask::UsedWorkspace;
use super::spans::Date;
use super::state::Figures;
use super::sums::Entry;
use super::teams::Teams;
use crate::domain::ledger::Session;
use crate::domain::places::{Identity, Workspace};

pub struct Known<'a> {
    figures: &'a Figures,
    zone: &'a Zone,
    teams: OnceCell<Teams<'a>>,
    sessions: OnceCell<BTreeMap<&'a Session, KnownSession<'a>>>,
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
        Known { figures, zone, teams: OnceCell::new(), sessions: OnceCell::new() }
    }

    pub fn teams(&self) -> &Teams<'a> {
        self.teams.get_or_init(|| Teams::of(&self.figures.rows))
    }

    pub fn session(&self, session: &Session) -> Option<KnownSession<'a>> {
        self.sessions.get_or_init(|| sessions(&self.figures.rows)).get(session).copied()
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

fn sessions(rows: &[Entry]) -> BTreeMap<&Session, KnownSession<'_>> {
    // Of two rows at one instant the later by name, so that their order does
    // not matter.
    let mut places: BTreeMap<&Session, (i64, &Identity)> = BTreeMap::new();
    let mut names: BTreeMap<&Session, (i64, &str)> = BTreeMap::new();
    for row in rows {
        let here = (row.at, &*row.workspace);
        places.entry(&row.session).and_modify(|held| *held = (*held).max(here)).or_insert(here);
        if !row.pane.name.is_empty() {
            let named = (row.at, row.pane.name.as_str());
            names.entry(&row.session).and_modify(|held| *held = (*held).max(named)).or_insert(named);
        }
    }
    let known = |(session, (_, workspace))| (session, KnownSession { workspace, pane: names.get(session).map(|(_, name)| *name) });
    places.into_iter().map(known).collect()
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::{agent, entry, in_pane, tokens, workspace};
    use super::super::teams::Team;
    use super::*;

    #[test]
    fn a_session_has_the_last_name_that_is_one_and_the_workspace_it_was_in_last() {
        let row = |at, name: &str| in_pane(name, Team::Unknown, entry(at, "s", tokens(1.0, 0.0, 0.0, 0.0)));
        let mut rows = [row(1, "First"), row(2, "Last"), workspace("ws-b", row(3, "")), agent("codex", row(9, "Another's"))];
        for _ in 0..rows.len() {
            rows.rotate_left(1);
            let sessions = sessions(&rows);
            assert_eq!(sessions.len(), 2);
            let told = sessions[&Session { agent: "claude".into(), id: "s".into() }];
            assert_eq!(told, KnownSession { workspace: &Identity::Token { id: "ws-b".into() }, pane: Some("Last") });
        }
        assert_eq!(sessions(&[row(1, "")]).into_values().next().unwrap().pane, None);
    }
}
