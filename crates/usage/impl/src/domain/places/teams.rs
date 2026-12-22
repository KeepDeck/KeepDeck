//! Which team old usage gets: a place stored before teams were recorded
//! names none, and what the deck and its session journal still know goes
//! with the workspace when that is closed. So it is taken over into the
//! ledger, once.
//!
//! - WHAT WAS RECORDED STAYS, a team as well as that there was none.
//! - THE SESSION'S OWN BINDING ANSWERS, the latest one. One that names no
//!   team leaves the usage unknown: its branch is not asked.
//! - WITHOUT A BINDING THE BRANCH ANSWERS, for the workspace that has the id
//!   and still has the name: the team bound last on it by then.
//! - IT IS DONE ONLY WHEN ALL COULD BE READ. A deck or a journal that could
//!   not be read, or was written by a newer build, is asked again at the next
//!   start.

use std::collections::BTreeMap;

use serde::Deserialize;
use ts_rs::TS;

use crate::domain::bucket::{Bucket, Slot};
use crate::domain::ledger::Session;
use crate::domain::model::{InferredBy, Place, TeamPlace};

/// What the deck and its session journal know of teams, as they were read at
/// the start.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub struct KnownTeams {
    pub deck: DeckRead,
    /// The name each of its workspaces has now, by id.
    pub workspaces: BTreeMap<String, String>,
    /// None when the file could not be read.
    pub journal: Option<ReadJournal>,
}

/// How the deck was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub enum DeckRead {
    Loaded,
    /// A newer build wrote it, and it was left alone.
    Newer,
    ReadFailed,
    /// It made no sense and was set aside; the app began with an empty one.
    Quarantined,
    /// It made no sense and could not be set aside.
    QuarantineFailed,
}

/// The session journal as its file has it.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "ReadSessionJournal")]
pub struct ReadJournal {
    /// In the file's order.
    pub bindings: Vec<Binding>,
    /// It has lines of a newer build, which this one cannot read.
    pub foreign: bool,
}

/// A session bound to a pane.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "SessionBinding")]
pub struct Binding {
    pub agent: String,
    pub session: String,
    pub workspace_id: String,
    pub branch: Option<String>,
    /// Unix ms; none when its time cannot be read.
    pub at: Option<f64>,
    /// The name of the pane's team; none when it was on none.
    pub team: Option<String>,
}

/// What is to be stored.
#[derive(Clone, Debug, PartialEq)]
pub struct Filling {
    pub teams: BTreeMap<(Session, Slot), TeamPlace>,
    /// With it all is done that ever will be.
    pub done: bool,
}

/// What `buckets`, all of the ledger's, get from what is known; none when
/// there is nothing to store.
pub fn filling<'a>(known: &KnownTeams, buckets: impl Iterator<Item = (&'a Session, &'a Slot, &'a Bucket)>) -> Option<Filling> {
    let deck_is_whole = match known.deck {
        DeckRead::Loaded => true,
        // Its journal is the last to know the workspaces that were lost.
        DeckRead::Quarantined => false,
        DeckRead::Newer | DeckRead::ReadFailed | DeckRead::QuarantineFailed => return None,
    };
    let journal = known.journal.as_ref()?;
    let history = History::of(journal);
    let mut teams = BTreeMap::new();
    let mut nothing_lacks_one = true;
    for (session, slot, bucket) in buckets.filter(|(_, _, bucket)| bucket.place.team.is_none()) {
        nothing_lacks_one = false;
        if let Some(team) = history.team(session, bucket, &known.workspaces) {
            teams.insert((session.clone(), slot.clone()), team);
        }
    }
    // An empty journal may be one that was lost.
    let journal_is_whole = !journal.foreign && !journal.bindings.is_empty();
    let done = deck_is_whole && (nothing_lacks_one || journal_is_whole);
    (done || !teams.is_empty()).then_some(Filling { teams, done })
}

/// The bindings, by what is asked of them.
struct History<'a> {
    /// By agent and session, when it was bound last, and to which team.
    latest: BTreeMap<(&'a str, &'a str), (f64, Option<&'a str>)>,
    /// By workspace and branch, the teams bound on it, oldest first.
    on_branch: BTreeMap<(&'a str, &'a str), Vec<(f64, &'a str)>>,
}

impl<'a> History<'a> {
    fn of(journal: &'a ReadJournal) -> History<'a> {
        let mut history = History { latest: BTreeMap::new(), on_branch: BTreeMap::new() };
        for binding in &journal.bindings {
            let Some(at) = binding.at.filter(|at| at.is_finite()) else { continue };
            let team = binding.team.as_deref().filter(|team| !team.is_empty());
            // Of two at one instant the later in the list.
            let latest = history.latest.entry((&binding.agent, &binding.session)).or_insert((at, team));
            if latest.0 <= at {
                *latest = (at, team);
            }
            if let (Some(team), Some(branch)) = (team, &binding.branch) {
                history.on_branch.entry((&binding.workspace_id, branch)).or_default().push((at, team));
            }
        }
        for teams in history.on_branch.values_mut() {
            teams.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        history
    }

    fn team(&self, session: &Session, bucket: &Bucket, workspaces: &BTreeMap<String, String>) -> Option<TeamPlace> {
        if let Some((_, team)) = self.latest.get(&(session.agent.as_str(), session.id.as_str())) {
            return team.map(|team| member(team, InferredBy::Journal));
        }
        let Place { workspace_id, workspace_name, worktree, .. } = &bucket.place;
        let branch = worktree.as_ref()?.branch.as_deref()?;
        workspaces.get(workspace_id).filter(|name| *name == workspace_name)?;
        let teams = self.on_branch.get(&(workspace_id.as_str(), branch))?;
        let by_then = teams.partition_point(|(at, _)| *at <= bucket.last_at);
        teams[..by_then].last().map(|(_, team)| member(team, InferredBy::Branch))
    }
}

/// The journal knows a team by its name alone.
fn member(name: &str, by: InferredBy) -> TeamPlace {
    TeamPlace::Member { id: String::new(), name: name.into(), role: String::new(), inferred: Some(by) }
}

#[cfg(test)]
pub mod fixtures {
    use super::*;

    pub fn binding(session: &str, at: f64, team: Option<&str>) -> Binding {
        Binding { agent: "claude".into(), session: session.into(), workspace_id: "ws".into(), branch: Some("feature/x".into()), at: Some(at), team: team.map(Into::into) }
    }

    pub fn known(bindings: Vec<Binding>) -> KnownTeams {
        let workspaces = BTreeMap::from([("ws".to_string(), "Workspace".to_string())]);
        KnownTeams { deck: DeckRead::Loaded, workspaces, journal: Some(ReadJournal { bindings, foreign: false }) }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{binding, known};
    use super::*;
    use crate::domain::model::{TokenCounts, Worktree};

    type Buckets = Vec<(Session, Slot, Bucket)>;

    /// One bucket of a session, last used at `at` on the branch.
    fn used(session: &str, at: f64) -> (Session, Slot, Bucket) {
        let worktree = Worktree { path: "/t".into(), branch: Some("feature/x".into()), repo: "/r".into() };
        let place = Place {
            workspace_id: "ws".into(),
            workspace_name: "Workspace".into(),
            workspace_cwd: "/r".into(),
            pane_id: "p".into(),
            pane_name: "claude".into(),
            worktree: Some(worktree),
            team: None,
        };
        let slot = Slot { quarter: at as i64, model: "m".into(), mode: String::new(), tier: 0 };
        let bucket = Bucket { tokens: TokenCounts::default(), count: 1, calls: 1, first_at: 0.0, last_at: at, place };
        (Session { agent: "claude".into(), id: session.into() }, slot, bucket)
    }

    fn fill(known: &KnownTeams, buckets: &Buckets) -> Option<Filling> {
        filling(known, buckets.iter().map(|(session, slot, bucket)| (session, slot, bucket)))
    }

    /// The team each bucket gets, and from where.
    fn got(known: &KnownTeams, buckets: &Buckets) -> Vec<Option<(String, InferredBy)>> {
        let teams = fill(known, buckets).map(|filling| filling.teams).unwrap_or_default();
        let of = |(session, slot, _): &(Session, Slot, Bucket)| match teams.get(&(session.clone(), slot.clone()))? {
            TeamPlace::Member { id, name, role, inferred: Some(by) } => {
                assert_eq!((id.as_str(), role.as_str()), ("", ""), "nobody knows them");
                Some((name.clone(), *by))
            }
            other => panic!("not an inferred team: {other:?}"),
        };
        buckets.iter().map(of).collect()
    }

    fn journal(team: &str) -> Option<(String, InferredBy)> {
        Some((team.into(), InferredBy::Journal))
    }

    fn branch(team: &str) -> Option<(String, InferredBy)> {
        Some((team.into(), InferredBy::Branch))
    }

    #[test]
    fn a_session_gets_the_team_of_its_latest_binding() {
        let one = vec![used("a", 5.0)];
        assert_eq!(got(&known(vec![binding("a", 1.0, Some("old")), binding("a", 9.0, Some("new"))]), &one), [journal("new")]);
        assert_eq!(got(&known(vec![binding("a", 9.0, Some("new")), binding("a", 1.0, Some("old"))]), &one), [journal("new")], "not the last in the file");
        let moved = Binding { workspace_id: "ws-2".into(), ..binding("a", 9.0, Some("new")) };
        assert_eq!(got(&known(vec![moved, binding("a", 1.0, Some("old"))]), &one), [journal("new")], "in whichever workspace");
        // The session was bound to another agent too.
        let other = Binding { agent: "codex".into(), ..binding("a", 9.0, Some("codex's")) };
        assert_eq!(got(&known(vec![binding("a", 1.0, Some("ours")), other]), &one), [journal("ours")]);
    }

    #[test]
    fn a_latest_binding_without_a_team_leaves_it_unknown() {
        let known = known(vec![binding("a", 1.0, Some("old")), binding("a", 2.0, None), binding("b", 1.0, Some("on the branch"))]);
        assert_eq!(got(&known, &vec![used("a", 5.0)]), [None]);
    }

    #[test]
    fn of_two_bindings_at_one_instant_the_later_in_the_list_counts_and_one_without_a_time_does_not() {
        let same = known(vec![binding("a", 1.0, Some("first")), binding("a", 1.0, Some("second"))]);
        assert_eq!(got(&same, &vec![used("a", 5.0), used("b", 5.0)]), [journal("second"), branch("second")]);
        let timeless = Binding { at: None, ..binding("a", 0.0, Some("no time")) };
        assert_eq!(got(&known(vec![timeless.clone()]), &vec![used("a", 5.0), used("b", 5.0)]), [None, None]);
        assert_eq!(got(&known(vec![binding("a", -1.0, Some("timed")), timeless]), &vec![used("a", 5.0)]), [journal("timed")]);
    }

    #[test]
    fn a_session_never_bound_gets_the_team_its_branch_had_by_then() {
        let known = known(vec![binding("x", 20.0, Some("later")), binding("y", 10.0, Some("sooner"))]);
        let buckets = vec![used("a", 9.0), used("a", 10.0), used("a", 19.0), used("a", 20.0), used("a", 99.0)];
        assert_eq!(got(&known, &buckets), [None, branch("sooner"), branch("sooner"), branch("later"), branch("later")]);
        let mut without = used("a", 99.0);
        without.2.place.worktree = None;
        assert_eq!(got(&known, &vec![without]), [None]);
    }

    #[test]
    fn a_branch_answers_only_for_the_workspace_that_still_has_the_name() {
        let known = known(vec![binding("x", 1.0, Some("t"))]);
        let mut elsewhere = used("a", 5.0);
        elsewhere.2.place.workspace_id = "ws-2".into();
        let mut renamed = used("b", 5.0);
        renamed.2.place.workspace_name = "Another".into();
        assert_eq!(got(&known, &vec![elsewhere, renamed, used("c", 5.0)]), [None, None, branch("t")]);
        let mut both = known.clone();
        both.workspaces.insert("ws-2".into(), "Workspace".into());
        let mut elsewhere = used("a", 5.0);
        elsewhere.2.place.workspace_id = "ws-2".into();
        assert_eq!(got(&both, &vec![elsewhere]), [None], "of one name, and the branch is the other's");
        let mut on_another = used("a", 5.0);
        on_another.2.place.worktree.as_mut().unwrap().branch = Some("feature/y".into());
        let mut on_none = used("b", 5.0);
        on_none.2.place.worktree.as_mut().unwrap().branch = None;
        assert_eq!(got(&known, &vec![on_another, on_none]), [None, None], "another branch of the same workspace");
    }

    #[test]
    fn what_was_recorded_stays_a_team_or_none() {
        let with = |team| {
            let mut bucket = used("a", 5.0);
            bucket.2.place.team = Some(team);
            bucket
        };
        let recorded = TeamPlace::Member { id: "team-1".into(), name: "own".into(), role: "lead".into(), inferred: None };
        let filled = fill(&known(vec![binding("a", 1.0, Some("t"))]), &vec![with(TeamPlace::None), with(recorded)]);
        assert_eq!(filled, Some(Filling { teams: BTreeMap::new(), done: true }));
    }

    #[test]
    fn it_is_done_only_when_all_could_be_read() {
        let lacking = vec![used("a", 5.0), used("nobody's", 0.0)];
        let whole = known(vec![binding("a", 1.0, Some("t"))]);
        let outcome = |known: &KnownTeams, buckets: &Buckets| fill(known, buckets).map(|filling| (filling.teams.len(), filling.done));
        assert_eq!(outcome(&whole, &lacking), Some((1, true)));
        for (deck, expected) in [(DeckRead::Quarantined, Some((1, false))), (DeckRead::Newer, None), (DeckRead::ReadFailed, None), (DeckRead::QuarantineFailed, None)] {
            assert_eq!(outcome(&KnownTeams { deck, ..whole.clone() }, &lacking), expected, "{deck:?}");
            assert_eq!(outcome(&KnownTeams { deck, ..whole.clone() }, &vec![]), None, "{deck:?}: nothing lacks one, and it is not done");
        }
        let with = |journal| KnownTeams { journal, ..whole.clone() };
        assert_eq!(outcome(&with(None), &lacking), None, "a journal that could not be read");
        assert_eq!(outcome(&with(None), &vec![]), None);
        let foreign = |bindings| with(Some(ReadJournal { bindings, foreign: true }));
        assert_eq!(outcome(&foreign(vec![binding("a", 1.0, Some("t"))]), &lacking), Some((1, false)), "a newer build knows more");
        assert_eq!(outcome(&foreign(vec![]), &vec![]), Some((0, true)), "nothing lacks one: a new user");
        assert_eq!(outcome(&known(vec![]), &lacking), None, "an empty journal may be a lost one");
        assert_eq!(outcome(&known(vec![]), &vec![]), Some((0, true)));
        assert_eq!(outcome(&known(vec![binding("else", 9.0, None)]), &lacking), Some((0, true)), "read well, and nobody knows more");
    }

    #[test]
    fn it_reads_as_the_page_writes_it() {
        let read: KnownTeams = serde_json::from_str(
            r#"{"deck":"quarantineFailed","workspaces":{"ws":"Workspace"},"journal":{"foreign":false,"bindings":[
                {"agent":"claude","session":"a","workspaceId":"ws","branch":"feature/x","at":1,"team":"t"},
                {"agent":"claude","session":"b","workspaceId":"ws","branch":null,"at":null,"team":null}]}}"#,
        )
        .expect("the wire the page sends");
        let bare = Binding { branch: None, at: None, ..binding("b", 0.0, None) };
        assert_eq!(read, KnownTeams { deck: DeckRead::QuarantineFailed, ..known(vec![binding("a", 1.0, Some("t")), bare]) });
    }
}
