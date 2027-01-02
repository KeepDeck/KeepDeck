//! Freeze the starting directory of each existing pane before a folder
//! can move. A session is addressed by project, agent and id together.
use super::{boot::Boot, create, start::StartFacts, State};
use crate::domain::command::{Revision, TeamSource};
use crate::domain::dir::Dir;
use crate::domain::doors::LinkedKey;
use crate::domain::ids::{AskId, PaneId, TeamId, ProjectId};
use crate::domain::journal::{Entry, Work};
use crate::domain::model::{Intent, Landing, SessionKey, Site};
use crate::domain::world::{DeckFacts, TeamAt, TeamAtFacts, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct BindingFacts {
    // Absent for the original migration. On subsequent cold reads only
    // these panes may change, even if a different team now owns them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub unresolved: Option<BTreeMap<PaneId, RecordedStart>>,
    pub sessions: BTreeMap<PaneId, String>,
    // None means the read failed, not an empty history.
    pub history: Option<SessionHistory>,
    /// The teams whose directory an older format tied to no project folder.
    #[serde(default)]
    pub unverified: BTreeSet<TeamId>,
    /// The linked checkout each of them has in its directory now. The host
    /// fills it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(skip)]
    pub registrations: BTreeMap<TeamId, LinkedKey>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct SessionHistory {
    pub records: BTreeMap<ProjectId, Vec<RecordedStart>>,
    pub garbage: u32,
    pub foreign: u32,
    pub ambiguous: Vec<AmbiguousSession>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct AmbiguousSession {
    pub project_id: ProjectId,
    pub session_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct RecordedStart {
    pub session_id: String,
    pub agent: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub team_id: Option<TeamId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bound_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum PaneStart {
    Fixed {
        cwd: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        branch: Option<String>,
    },
    // Copy the original path and branch verbatim. Dir is only a comparison
    // key and can no longer reproduce the exact spelling from the file.
    Team,
    // Preserve the original placement as evidence, never as a launch path.
    Unresolved,
    // The full intent stays on this pane's team until settlement.
    Pending,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct DeckMigration {
    pub revision: Revision,
    /// What proves which project folder a team's directory belongs to. A
    /// team with no proof keeps its directory and is not named here.
    pub sources: BTreeMap<TeamId, TeamSource>,
    pub starts: BTreeMap<PaneId, PaneStart>,
}

/// A gap in the cold read. The journal owner must still match this exact
/// binding on the saved pane and check its own current index before writing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct MissingBinding {
    pub project: ProjectId,
    pub pane: PaneId,
    pub conversation: SessionKey,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Pending {
    pub ask: AskId,
    pub plan: DeckMigration,
    pub deck: DeckFacts,
    pub starts: StartFacts,
    pub candidates: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
enum DisputedBinding {
    WithPane {
        project: ProjectId,
        source: SessionKey,
        bound_at: Option<String>,
        start: Option<Dir>,
    },
    Legacy(ProjectId, SessionKey, Option<String>),
}

impl DisputedBinding {
    fn epoch(&self) -> (&ProjectId, &SessionKey, Option<&str>) {
        match self {
            Self::WithPane {
                project,
                source,
                bound_at,
                ..
            }
            | Self::Legacy(project, source, bound_at) => (project, source, bound_at.as_deref()),
        }
    }

    fn start(&self) -> Option<&Dir> {
        match self {
            Self::WithPane { start, .. } => start.as_ref(),
            Self::Legacy(..) => None,
        }
    }
}

/// Where a recorded session started, with the project that keeps the record.
/// One saved before its project was kept may be any project's.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum HistoryStart {
    Of { project: ProjectId, cwd: Dir },
    Unowned(Dir),
}

/// Missing lines may refer to any key. An old agentless event, on the
/// other hand, names one project and id, but may belong to either agent.
/// Neither proves a path free across projects (including filesystem aliases).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Usage {
    #[serde(default)]
    pub history: BTreeSet<HistoryStart>,
    // A cold pane contradicted this exact binding. Sealing the session
    // does not repair it. Keep the saved pane's start after it closes.
    #[serde(default)]
    disputed: BTreeSet<DisputedBinding>,
    incomplete: bool,
    ambiguous: Vec<AmbiguousSession>,
    // Only unresolved starts must be cleared from the world at boot.
    pub panes: BTreeSet<PaneId>,
    // These starts are known, but closing or rebinding their panes would
    // lose the only record of a session until the next complete read.
    #[serde(default)]
    unrecorded: BTreeSet<PaneId>,
    #[serde(default)]
    pub missing_bindings: Vec<MissingBinding>,
}

impl Usage {
    pub(super) fn disputed(&self, project: &ProjectId, source: &SessionKey, row: &RecordedStart) -> bool {
        self.disputed_starts(project, source, row).is_some()
    }

    /// A dispute can have no saved start, including when read in its older form.
    pub(super) fn disputed_starts(
        &self,
        project: &ProjectId,
        source: &SessionKey,
        row: &RecordedStart,
    ) -> Option<Vec<&Dir>> {
        let epoch = (project, source, row.bound_at.as_deref());
        let mut matches = self
            .disputed
            .iter()
            .filter(|binding| binding.epoch() == epoch)
            .peekable();
        matches.peek()?;
        Some(matches.filter_map(DisputedBinding::start).collect())
    }

    /// The folders recorded sessions started in, without the records of the
    /// project that has `ended`: a folder another project recorded too stays.
    pub(super) fn starts<'a>(&'a self, ended: Option<&'a ProjectId>) -> impl Iterator<Item = &'a Dir> {
        self.history.iter().filter_map(move |start| match start {
            HistoryStart::Of { project, .. } if Some(project) == ended => None,
            HistoryStart::Of { cwd, .. } | HistoryStart::Unowned(cwd) => Some(cwd),
        })
    }

    pub fn unknown(&self) -> bool {
        self.incomplete || !self.ambiguous.is_empty()
    }

    pub(super) fn uncertain(&self, project: &ProjectId, id: &str) -> bool {
        self.incomplete || self.ambiguous.iter().any(|key| &key.project_id == project && key.session_id == id)
    }

    pub fn project_unknown(&self, project: &ProjectId) -> bool {
        self.incomplete || self.ambiguous.iter().any(|key| &key.project_id == project)
    }

    pub(super) fn holds_pane(&self, pane: &PaneId) -> bool {
        self.panes.contains(pane) || self.unrecorded.contains(pane)
    }

    pub fn blocks(&self, intent: &Intent) -> bool {
        if !self.unknown() {
            return false;
        }
        match intent {
            Intent::Continue { project, source, landing, .. } => self.uncertain(project, &source.session)
                || matches!(landing, Landing::NewTeam { site: Site::New { .. }, .. }),
            Intent::Restart { pane, .. } | Intent::Relocate { pane, .. } | Intent::Reassign { pane, .. }
            | Intent::RetryPlan { pane, .. } | Intent::DismissOccupied { pane, .. } => self.holds_pane(pane),
            Intent::Disband { consent, .. } | Intent::CloseProject { consent, .. } =>
                !consent.folders.is_empty() || !consent.tickets.is_empty(),
            Intent::RemoveUnheld { .. } | Intent::CreateTeam { site: Site::New { .. }, .. }
            | Intent::ChangeTeamTarget { site: Site::New { .. }, .. } => true,
            _ => false,
        }
    }

    pub fn holds(&self, entry: &Entry) -> bool {
        self.unknown() && match &entry.work {
            Work::Close { consent, removals, panes, .. } => !removals.is_empty()
                || panes.iter().any(|id| self.holds_pane(id))
                || !consent.folders.is_empty() || !consent.tickets.is_empty()
                || self.project_unknown(&entry.project),
            Work::Fork { .. } | Work::RemoveUnheld { .. } | Work::ManageWorktree { .. } => true,
            // A move decides for itself: a saved one needs no history.
            Work::Create { .. } | Work::MoveTeam { .. } | Work::Archive { .. } => false,
        }
    }
}

impl BindingFacts {
    fn recorded(&self, project: &ProjectId, agent: &str, id: &str) -> Result<Option<&RecordedStart>, ()> {
        let history = self.history.as_ref().ok_or(())?;
        let mut matches = history.records.get(project).into_iter().flatten()
            .filter(|record| record.agent == agent && record.session_id == id);
        let found = matches.next();
        if matches.next().is_some() || found.is_some_and(|record| record.cwd.trim().is_empty()) {
            return Err(());
        }
        Ok(found)
    }

    pub(super) fn plan(&self, state: &State, deck: &DeckFacts, starts: &StartFacts) -> Result<(Option<DeckMigration>, Usage), ()> {
        let mut usage = Usage {
            history: self.history.iter().flat_map(|h| &h.records)
                .flat_map(|(id, rows)| rows.iter().map(move |r| HistoryStart::Of { project: id.clone(), cwd: Dir::new(&r.cwd) }))
                .collect(),
            incomplete: self.history.as_ref().is_none_or(|h| h.garbage != 0 || h.foreign != 0),
            ambiguous: self.history.as_ref().map(|h| h.ambiguous.clone()).unwrap_or_default(),
            ..Usage::default()
        };
        let plan = self.migration(state, deck, starts, &mut usage)?;
        self.check_bindings(deck, starts, plan.as_ref(), &mut usage);
        Ok((plan, usage))
    }

    // Only the pane's own saved start (or the migration about to save it)
    // can supply the missing record. Two owners of one key prove neither.
    fn check_bindings(&self, deck: &DeckFacts, starts: &StartFacts, plan: Option<&DeckMigration>, usage: &mut Usage) {
        let mut owners = BTreeMap::new();
        for project_record in &deck.projects {
            for pane in &project_record.panes {
                let Some(fact) = starts.panes.get(&pane.id) else { continue };
                let Some(key) = &fact.conversation else { continue };
                if pane.remote || fact.remote || fact.project != project_record.id || !fact.bound
                    || key.agent != fact.agent || key.session.trim().is_empty() || self.sessions.get(&pane.id) != Some(&key.session)
                {
                    continue;
                }
                let fixed = match plan.and_then(|plan| plan.starts.get(&pane.id)) {
                    Some(PaneStart::Team | PaneStart::Fixed { .. }) => true,
                    Some(PaneStart::Pending | PaneStart::Unresolved) => false,
                    None => pane.start.is_some(),
                };
                let record = self.recorded(&project_record.id, &key.agent, &key.session);
                if let Ok(Some(row)) = record {
                    if row.team_id.as_ref().is_some_and(|id| id != &pane.team)
                        || pane.start.as_ref().is_some_and(|cwd| *cwd != Dir::new(&row.cwd))
                    {
                        usage.disputed.insert(DisputedBinding::WithPane {
                            project: project_record.id.clone(),
                            source: key.clone(),
                            bound_at: row.bound_at.clone(),
                            start: pane.start.clone(),
                        });
                    }
                }
                if usage.unknown() {
                    // A fixed start may predate this read. Only a record of
                    // that same location can stand in for the saved pane.
                    let recorded = matches!(record, Ok(Some(row)) if pane.start.as_ref().is_none_or(|cwd| *cwd == Dir::new(&row.cwd)));
                    if fixed && !recorded {
                        usage.unrecorded.insert(pane.id);
                    }
                } else if matches!(record, Ok(None)) {
                    owners.entry((&project_record.id, key)).and_modify(|owner| *owner = None).or_insert(fixed.then_some(pane.id));
                }
            }
        }
        usage.missing_bindings = owners.into_iter().filter_map(|((project, conversation), pane)| {
            Some(MissingBinding { project: project.clone(), pane: pane?, conversation: conversation.clone() })
        }).collect()
    }

    /// A team stands in a project folder itself, or in the checkout its
    /// receipt says was made from one. An equal repository proves neither,
    /// however many folders there are, and a checkout made again at the same
    /// path is another one.
    fn sources(&self, state: &State, journal: &[Entry], deck: &DeckFacts) -> BTreeMap<TeamId, TeamSource> {
        let world = World::from_facts(deck);
        let source = |id: &TeamId| {
            let row = world.teams.get(id)?;
            let TeamAt::Attached { cwd, .. } = &row.at else { return None };
            // An unfinished move knows its team by the target saved then.
            if journal.iter().any(|entry| matches!(&entry.work, Work::MoveTeam { team, .. } if team == id)) {
                return None;
            }
            let project_record = world.projects.get(&row.project)?;
            if let Some(folder) = project_record.folder_at(cwd) {
                return Some(TeamSource { folder_id: folder.id.clone(), registration: None });
            }
            let found = Some(self.registrations.get(id)?);
            let mut proven = state.receipts.iter()
                .filter(|receipt| &receipt.team == id && receipt.project == row.project
                    && &receipt.ticket.path == cwd && receipt.ticket.issue.is_none())
                .filter_map(|receipt| create::made_source(project_record, &receipt.ticket))
                .filter(|source| source.registration.as_ref() == found);
            let source = proven.next()?;
            let common = project_record.folder(&source.folder_id)?.common.as_ref();
            (common.is_some() && common == row.common.as_ref() && proven.all(|other| other == source)).then_some(source)
        };
        self.unverified.iter().filter_map(|id| Some((id.clone(), source(id)?))).collect()
    }

    fn migration(&self, state: &State, deck: &DeckFacts, starts: &StartFacts, usage: &mut Usage) -> Result<Option<DeckMigration>, ()> {
        let Boot::Waiting { journal } = &state.boot else { return Err(()) };
        let sources = self.sources(state, journal, deck);
        let started = self.unresolved.as_ref().is_some_and(BTreeMap::is_empty);
        if started && sources.is_empty() {
            return Ok(None);
        }
        let revision = Revision(starts.deck_rev.0.checked_add(1).ok_or(())?);
        if !state.accepts_revision(revision) {
            return Err(());
        }
        let mut plan = DeckMigration { revision, sources, starts: BTreeMap::new() };
        if started {
            return Ok(Some(plan));
        }
        for project_record in &deck.projects {
            for team in &project_record.teams {
                match &team.at {
                    TeamAtFacts::Attached { cwd, .. } if cwd.as_str().is_empty() => return Err(()),
                    TeamAtFacts::Attached { .. } => {}
                    TeamAtFacts::Provisioning { repo, path, branch, base } => {
                        // A pending row must not inherit another ticket. A
                        // matching request still grants no permission to run Git.
                        // A row that names no repository contradicts none: it
                        // stays unplaced, whatever the ticket says.
                        let repo = repo.as_ref().filter(|repo| !repo.as_str().is_empty());
                        for entry in journal {
                            let (owner, ticket) = match &entry.work {
                                Work::Create { team, ticket } | Work::Fork { team: Some(team), ticket: Some(ticket), .. } => (team, ticket),
                                _ => continue,
                            };
                            if owner == &team.id && (entry.project != project_record.id || repo.is_some_and(|repo| repo != &ticket.repo)
                                || path != &ticket.path || branch.as_ref() != Some(&ticket.branch) || base != &ticket.base)
                            {
                                return Err(());
                            }
                        }
                    }
                }
            }
            for pane in &project_record.panes {
                let fact = starts.panes.get(&pane.id).ok_or(())?;
                if fact.project != project_record.id || fact.team != pane.team || fact.bound != self.sessions.contains_key(&pane.id) {
                    return Err(());
                }
                let team = project_record.teams.iter().find(|team| team.id == pane.team).ok_or(())?;
                let original = self.unresolved.as_ref().and_then(|rows| rows.get(&pane.id));
                if self.unresolved.is_some() && original.is_none() {
                    continue;
                }
                let session = self.sessions.get(&pane.id);
                if session.is_some_and(String::is_empty) || original.is_some_and(|row| {
                    row.cwd.trim().is_empty() || row.agent != fact.agent || session != Some(&row.session_id)
                }) {
                    return Err(());
                }
                let start = match session {
                    Some(id) if usage.uncertain(&project_record.id, id) => {
                        if !usage.panes.insert(pane.id) {
                            return Err(());
                        }
                        if original.is_some() {
                            continue;
                        }
                        if !matches!(team.at, TeamAtFacts::Attached { .. }) {
                            return Err(());
                        }
                        PaneStart::Unresolved
                    }
                    Some(id) => match self.recorded(&project_record.id, &fact.agent, id)?.or(original) {
                        Some(record) => PaneStart::Fixed { cwd: record.cwd.clone(), branch: record.branch.clone() },
                        None if matches!(team.at, TeamAtFacts::Attached { .. }) => PaneStart::Team,
                        None => return Err(()),
                    },
                    None if matches!(team.at, TeamAtFacts::Attached { .. }) => PaneStart::Team,
                    None => PaneStart::Pending,
                };
                if plan.starts.insert(pane.id, start).is_some() {
                    return Err(());
                }
            }
        }
        if let Some(rows) = &self.unresolved {
            if rows.len() != plan.starts.len() + usage.panes.len() {
                return Err(());
            }
            if plan.starts.is_empty() && plan.sources.is_empty() {
                return Ok(None);
            }
        }
        Ok(Some(plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_usage_saved_before_the_pane_start_and_the_project_were_kept() {
        let usage: Usage = serde_json::from_str(
            r#"{"history":["/old"],"disputed":[["project_record",{"agent":"cli","session":"lead"},"1"]],"incomplete":false,"ambiguous":[],"panes":[]}"#,
        )
        .unwrap();
        let project = ProjectId("ws".into());
        assert!(usage.starts(Some(&project)).eq([&Dir::new("/old")]), "no known project, so it holds");
        let source = SessionKey {
            agent: "cli".into(),
            session: "lead".into(),
        };
        let mut row = RecordedStart {
            session_id: source.session.clone(),
            agent: source.agent.clone(),
            cwd: "/kernel".into(),
            branch: None,
            team_id: None,
            bound_at: Some("1".into()),
        };
        assert!(usage
            .disputed_starts(&project, &source, &row)
            .is_some_and(|starts| starts.is_empty()));
        row.bound_at = Some("2".into());
        assert!(!usage.disputed(&project, &source, &row));
    }
}
