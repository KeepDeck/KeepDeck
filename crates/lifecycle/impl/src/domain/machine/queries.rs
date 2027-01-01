//! What doors ask of the machine's state without changing it: the offer of a
//! Close or archive dialog, a place for a new team, who holds a folder, and
//! what a workspace's task board is told of it.

use super::{capture, create, Kind, State};
use crate::domain::dir::Dir;
use crate::domain::doors::Observations;
use crate::domain::ids::{AttemptId, OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::journal::{CreationPlan, Receipt, Ticket};
use crate::domain::model::{Consent, Folder, Intent, Place, Refusal, TreeSource};
use crate::domain::places;
use crate::domain::world::{ProjectFolder, TeamAt};
use keepdeck_lifecycle_api::SessionId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod folder_change;
pub use folder_change::{ChangeCheck, FolderChange, FolderChangeAction, FolderChangePlan};
mod folder_usage;
pub(super) use folder_usage::{folder_usage, FolderUsageFacts};
pub use folder_usage::{FolderUsage, FolderUser, LocationUser};
mod team_target;
pub use team_target::{previous_target, CheckedTeamTarget, ExistingTeamTarget, McpTeamSite, PreviousTeamTarget, TeamTargetPreview, TeamTargetRequest};

/// A missing final entry and the volume its physical parent is on now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MissingDirectory {
    pub path: Dir,
    pub device: u64,
}

/// Host observations for one reading of the page's journal index.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FolderUsageDisk {
    pub inspection: Option<Observations>,
    pub resolved: BTreeMap<Dir, Dir>,
    #[serde(default)]
    pub missing: BTreeMap<Dir, MissingDirectory>,
    pub journal_confirmed: bool,
}

/// Evidence for the same check during preview and under the write hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FolderChangeDisk {
    pub usage: FolderUsageDisk,
    pub candidate: crate::domain::doors::Inspection,
    pub worktree_links: BTreeMap<Dir, Dir>,
}

/// One reading of the page's journal and agent contributions, at the same
/// revision as the pane facts. Only the machine can locate the selection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct FolderUsageRead {
    #[ts(type = "number")]
    pub page: u64,
    pub seq: u32,
    pub workspace: WorkspaceId,
    pub instance: String,
    pub folder_id: String,
    pub history: super::migration::SessionHistory,
    // Absent until the journal owner has read the file and all writes
    // have been acknowledged, including any removals from the index.
    pub journal_lines: Option<usize>,
    pub supports_resume: BTreeMap<String, bool>,
}

impl FolderUsageRead {
    fn same_revision(&self, state: &State) -> bool {
        state.page == self.page
            && state.starts.facts.as_ref().is_some_and(|facts| facts.seq == self.seq)
    }

    pub(super) fn current_for_detach(&self, state: &State) -> bool {
        self.same_revision(state) && super::roots::live_binding(state, &self.workspace, &self.instance)
    }

    pub fn current(&self, state: &State) -> bool {
        if super::project::detaching_primary(state, &self.workspace) {
            return self.current_for_detach(state);
        }
        self.same_revision(state)
            && state.plugin_roots().0.get(&self.workspace).is_some_and(|root| root.instance == self.instance)
    }

    pub fn answer(&self, state: &State, disk: &FolderUsageDisk) -> FolderUsage {
        self.usage(state, disk, None, disk.inspection.as_ref())
    }

    fn usage(
        &self,
        state: &State,
        disk: &FolderUsageDisk,
        moved: Option<&mut ProjectFolder>,
        inspection: Option<&Observations>,
    ) -> FolderUsage {
        let facts = FolderUsageFacts {
            history: Some(&self.history),
            supports_resume: &self.supports_resume,
            inspection,
            resolved: &disk.resolved,
        };
        let usage = folder_usage(state, &self.workspace, &self.folder_id, moved, facts);
        match usage {
            FolderUsage::Free if !disk.journal_confirmed => FolderUsage::Unknown { users: Vec::new() },
            FolderUsage::InUse { users } if !disk.journal_confirmed => FolderUsage::Unknown { users },
            other => other,
        }
    }
}

/// The whole offer of a Close or archive dialog. The dialog shows it and
/// freezes it as the consent; at the confirm the machine checks it again
/// under its capture — what is gone narrows it, a change of what the
/// operation is asks for a new preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct Preview {
    /// Refused now, and why.
    pub refusal: Option<Refusal>,
    /// The panes whose processes it stops.
    pub stops: Vec<PaneId>,
    /// The folders it may delete.
    pub folders: Vec<Folder>,
    /// Creations still out: what their tickets make is deleted too.
    pub creations: Vec<OpId>,
    /// An agent's close of the last member of its team: the team, which the
    /// dialog offers to disband instead — with its own offer.
    pub last_of: Option<(TeamId, Box<Preview>)>,
}

/// What a workspace's task board is told of it: the teams it holds, by which
/// the board reconciles assignments, and whether it is forgotten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardFacts {
    /// None until the deck has loaded whole, and for a workspace the world
    /// does not hold: no board is cut down by a deck that was not read, or
    /// by a world that does not know its workspace.
    pub teams: Option<Vec<TeamId>>,
    pub leaving: Vec<TeamId>,
    pub forgotten: bool,
}

pub fn board_facts(state: &State, workspace: &WorkspaceId) -> BoardFacts {
    let held = state.boot.cleans() && state.world.workspaces.contains_key(workspace);
    let teams = held.then(|| state.world.teams_of(workspace));
    let leaving = teams.iter().flatten().filter(|id| state.forgotten.teams.contains(*id)).cloned().collect();
    BoardFacts { teams, leaving, forgotten: state.forgotten.source(workspace, None, None) }
}

fn empty(refusal: Option<Refusal>) -> Preview {
    Preview { refusal, stops: Vec::new(), folders: Vec::new(), creations: Vec::new(), last_of: None }
}

/// A directory borrowed from the user or a registration seen only on
/// the deck cannot authorize cleanup. A reused location is ambiguous.
pub(super) fn owner<'a>(state: &'a State, teams: &[TeamId], path: &Dir, branch: Option<&str>) -> Option<&'a Receipt> {
    let mut matching = state.receipts.iter().filter(|r| teams.contains(&r.team) && r.ticket.path == *path && Some(r.ticket.branch.as_str()) == branch);
    let r = matching.next()?;
    let ticket = &r.ticket;
    (matching.next().is_none() && ticket.issue.is_none()
        && ticket.plan.as_ref().is_some_and(|p| !p.attempt.is_empty())
        && ticket.birth.as_ref().is_some_and(|birth| birth.made_directory)).then_some(r)
}

/// The preview can exclude sessions the close itself will stop. The
/// cleanup also checks all remaining users once the stops have settled.
pub fn preview_owner<'a>(state: &'a State, folder: &Folder) -> Option<(&'a Ticket, crate::domain::doors::Protection)> {
    let teams: Vec<_> = state.world.teams.iter().filter(|(_, row)| {
        matches!(&row.at, TeamAt::Attached { cwd, branch } if cwd == &folder.path && branch == &folder.branch)
    }).map(|(id, _)| id.clone()).collect();
    let receipt = owner(state, &teams, &folder.path, folder.branch.as_deref())?;
    if receipt.ticket.repo != folder.repo { return None }
    let mut paths = state.usage.history.iter().cloned().collect::<Vec<_>>();
    paths.extend(state.world.folders().map(|folder| folder.path.clone()));
    paths.extend(state.world.teams.iter().filter(|(id, _)| !teams.contains(id)).filter_map(|(_, row)| row.at.folder().cloned()));
    Some((&receipt.ticket, super::managed::projects(state, paths)))
}

/// The folders a teardown of `teams` may delete: each team's own folder,
/// never the workspace's root, and none with another team that stays anywhere
/// in it, since a removal takes all that is under it — and the creations still out, whose checkout is the close's only once
/// git says their ticket made it.
fn deletable(state: &State, workspace: &WorkspaceId, teams: &[TeamId]) -> (Vec<Folder>, Vec<OpId>) {
    if state.usage.unknown() {
        return (Vec::new(), Vec::new());
    }
    if !state.world.workspaces.contains_key(workspace) { return (Vec::new(), Vec::new()) }
    let leaving: BTreeSet<&TeamId> = teams.iter().collect();
    let mut folders = Vec::new();
    let mut creations = Vec::new();
    for team in teams {
        let Some(row) = state.world.teams.get(team) else { continue };
        let (path, branch) = match &row.at {
            TeamAt::Attached { cwd, branch } => (cwd.clone(), branch.clone()),
            TeamAt::Creating { op, .. } => {
                creations.push(*op);
                continue;
            }
            // A failed creation proves nothing about its ticket's path: git
            // may have refused because another checkout stands there.
            TeamAt::Failed { .. } | TeamAt::Unplaced { .. } => continue,
        };
        if state.world.folders().any(|folder| path.overlaps(&folder.path)) || folders.iter().any(|folder: &Folder| folder.path == path) {
            continue;
        }
        let shared = state.world.teams.iter().any(|(other, row)| !leaving.contains(other) && row.at.folder().is_some_and(|held| path.contains(held)));
        let Some(receipt) = owner(state, std::slice::from_ref(team), &path, branch.as_deref()) else { continue };
        if !shared && receipt.workspace == *workspace {
            folders.push(Folder { repo: receipt.ticket.repo.clone(), path, branch, stays: false });
        }
    }
    (folders, creations)
}

/// What a Close would end and may delete now: the facts its dialog shows,
/// and what its confirm is held to.
pub struct Offer {
    pub stops: Vec<PaneId>,
    pub folders: Vec<Folder>,
    /// Creations still out.
    pub creations: Vec<OpId>,
}

impl Offer {
    fn preview(self, refusal: Option<Refusal>) -> Preview {
        Preview { refusal, stops: self.stops, folders: self.folders, creations: self.creations, last_of: None }
    }

    /// Whether a Close confirmed on `consent` would do more than its dialog
    /// showed: end an agent it did not show, or — when the person agreed to
    /// delete — offer a worktree or a creation it did not. What has gone
    /// since only narrows it.
    pub fn outgrows(&self, consent: &Consent) -> bool {
        let unseen_stop = self.stops.iter().any(|pane| !consent.stops.contains(pane));
        let deletes = !consent.folders.is_empty() || !consent.tickets.is_empty();
        let unseen_folder = self.folders.iter().any(|folder| !consent.folders.iter().any(|agreed| agreed.repo == folder.repo && agreed.path == folder.path && agreed.branch == folder.branch));
        let unseen_creation = self.creations.iter().any(|op| !consent.tickets.contains(op));
        unseen_stop || (deletes && (unseen_folder || unseen_creation))
    }

    /// The consent a confirmed Close is held to: what the person agreed to
    /// that is still on offer and git can remove. A folder another team works in since is not
    /// the close's to delete — nor are that team's sessions in it its to
    /// stop. An agreed creation's checkout joins the folders only once git
    /// says its ticket made it (`create::hand_over`).
    pub fn agreed(&self, consent: Consent) -> Consent {
        let folders = consent.folders.into_iter().filter(|agreed| !agreed.stays && self.folders.iter().any(|offered| offered == agreed)).collect();
        let tickets = consent.tickets.into_iter().filter(|op| self.creations.contains(op)).collect();
        Consent { stops: consent.stops, folders, tickets }
    }
}

/// An agent's own close ends its pane and deletes nothing: its team, and
/// the team's folder, stay.
pub fn close_agent_offer(pane: PaneId) -> Offer {
    Offer { stops: vec![pane], folders: Vec::new(), creations: Vec::new() }
}

/// The panes still landing in the workspace — on `team`, or on any team for
/// a whole-workspace close — that are not members yet. A Close begun now
/// waits for them and takes them.
fn landing(state: &State, workspace: &WorkspaceId, team: Option<&TeamId>) -> Vec<PaneId> {
    state
        .ops
        .values()
        .filter(|op| &op.workspace == workspace)
        .filter_map(|op| create::landing(op, state.saved))
        .filter(|(onto, _)| team.is_none_or(|team| onto == team))
        .map(|(_, pane)| pane)
        .collect()
}

fn with_landing(mut stops: Vec<PaneId>, landing: Vec<PaneId>) -> Vec<PaneId> {
    for pane in landing {
        if !stops.contains(&pane) {
            stops.push(pane);
        }
    }
    stops
}

pub fn disband_offer(state: &State, workspace: &WorkspaceId, team: &TeamId) -> Offer {
    let (folders, creations) = deletable(state, workspace, std::slice::from_ref(team));
    let stops = with_landing(state.world.members(team), landing(state, workspace, Some(team)));
    Offer { stops, folders, creations }
}

pub fn close_workspace_offer(state: &State, workspace: &WorkspaceId) -> Offer {
    let (folders, creations) = deletable(state, workspace, &state.world.teams_of(workspace));
    let stops = with_landing(state.world.panes_of(workspace), landing(state, workspace, None));
    Offer { stops, folders, creations }
}

pub fn preview(state: &State, intent: &Intent) -> Preview {
    if !state.open() {
        return empty(Some(Refusal::BarrierUp));
    }
    let workspace = intent.workspace();
    if !state.world.workspaces.contains_key(workspace) {
        return empty(Some(Refusal::NotFound));
    }
    match intent {
        // Each refusal is its intent's own rule, so the dialog never says
        // what the confirm would not.
        Intent::CloseAgent { pane, .. } => {
            let refusal = capture::close_agent_blocked(state, workspace, pane);
            if refusal == Some(Refusal::NotFound) {
                return empty(refusal);
            }
            let team = state.world.panes.get(pane).map(|row| row.team.clone());
            let last_of = team.filter(|team| state.world.members(team) == [*pane]).map(|team| {
                let disband = Intent::Disband { workspace: workspace.clone(), team: team.clone(), consent: Default::default() };
                (team, Box::new(preview(state, &disband)))
            });
            Preview { last_of, ..close_agent_offer(*pane).preview(refusal) }
        }
        Intent::Disband { team, .. } => {
            let refusal = capture::disband_blocked(state, workspace, team);
            if refusal == Some(Refusal::NotFound) {
                return empty(refusal);
            }
            disband_offer(state, workspace, team).preview(refusal)
        }
        Intent::CloseWorkspace { .. } => {
            let refusal = capture::close_workspace_blocked(state, workspace);
            close_workspace_offer(state, workspace).preview(refusal)
        }
        Intent::Archive { .. } => {
            let refusal = capture::archive_blocked(state, workspace);
            Preview { refusal, stops: super::teardown::archive_marks(&state.world, workspace).suspend, folders: Vec::new(), creations: Vec::new(), last_of: None }
        }
        _ => empty(None),
    }
}

/// What holds a place, as the machine knows it; the disk's word is the door's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum PlaceHeld {
    UsageUnknown,
    /// A team runs there.
    Team,
    /// A creation is making a worktree there.
    Creation,
    /// A cleanup not done yet holds it.
    Cleanup,
    /// Something is on disk there: the folder, or a branch of that name.
    Disk,
}

/// The answer of the place hint: the place a new team would get, or what
/// holds the place typed by hand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Location {
    pub place: Option<Place>,
    pub held: Option<PlaceHeld>,
    /// What to create a free place from, for [`Site::New`](crate::domain::model::Site::New).
    pub source: Option<TreeSource>,
    /// Where the asking team runs now, for a change of its target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previous: Option<PreviousTeamTarget>,
}

/// The choice of `folder` as its plan found it on disk. None until the page
/// has confirmed the project's folders.
pub fn tree_source(state: &State, workspace: &WorkspaceId, folder: &ProjectFolder, plan: &CreationPlan) -> Option<TreeSource> {
    let root = state.plugin_roots().0.get(workspace)?;
    Some(TreeSource {
        instance: root.instance.clone(), folder_id: folder.id.clone(), checkout: plan.checkout_key(&folder.path),
    })
}

/// The first place a new team of this folder would get now, from `from`,
/// with its number — the hint of the agent dialog; the decision is the
/// creation's own. A place the disk holds is skipped by asking past its number.
pub fn suggest(state: &State, workspace: &WorkspaceId, folder: Option<&str>, from: u32) -> Option<(u32, Place)> {
    if state.usage.unknown() {
        return None;
    }
    let ws = state.world.workspaces.get(workspace)?;
    let source = ws.tree_source(folder)?;
    let (base, name) = (&ws.tree_base(source)?, ws.tree_name(source));
    let held = create::held_except(state, Some(source), None);
    let n = places::first_free(&held, base, name, from)?;
    Some((n, Place { path: places::path(base, name, n), branch: places::branch(name, n) }))
}

/// What holds a place typed by hand for a folder of `workspace`, if anything
/// does, by the rule a creation meets (`create::held_except`): any
/// workspace's path, and the branches of the folder's own repository.
pub fn check(state: &State, workspace: &WorkspaceId, folder: Option<&str>, place: &Place) -> Option<PlaceHeld> {
    let source = state.world.workspaces.get(workspace).and_then(|ws| ws.tree_source(folder));
    for (id, team) in &state.world.teams {
        let branches = source.is_some_and(|folder| create::shares_branches(state, folder, id, team, false));
        match &team.at {
            TeamAt::Attached { cwd, branch } if *cwd == place.path || (branches && branch.as_ref().is_some_and(|b| places::conflicts(b, &place.branch))) => {
                return Some(PlaceHeld::Team);
            }
            TeamAt::Unplaced { path, branch } if path.as_ref() == Some(&place.path) || (branches && branch.as_ref().is_some_and(|b| places::conflicts(b, &place.branch))) => {
                return Some(PlaceHeld::Creation);
            }
            TeamAt::Creating { ticket, .. } | TeamAt::Failed { ticket } if ticket.path == place.path || (branches && places::conflicts(&ticket.branch, &place.branch)) => {
                return Some(PlaceHeld::Creation);
            }
            _ => {}
        }
    }
    let held = create::held_except(state, source, None);
    held.holds(&place.path, &place.branch).then_some(PlaceHeld::Cleanup)
        .or_else(|| state.usage.unknown().then_some(PlaceHeld::UsageUnknown))
}

/// One holder of a folder, for the worktree table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Claim {
    UsageUnknown,
    Team { team: TeamId },
    Session { session: SessionId },
    /// A launch admitted into it, not yet a session.
    Launch { attempt: AttemptId },
    Creation { op: OpId },
    /// An operation deleting it, or a cleanup it owes.
    Removal { op: OpId },
}

/// Who holds this folder.
pub fn claims(state: &State, dir: &Dir) -> Vec<Claim> {
    let mut claims = Vec::new();
    for (id, team) in &state.world.teams {
        match &team.at {
            TeamAt::Attached { cwd, .. } if cwd == dir => claims.push(Claim::Team { team: id.clone() }),
            TeamAt::Unplaced { path: Some(path), .. } if path == dir => claims.push(Claim::Team { team: id.clone() }),
            TeamAt::Failed { ticket } if &ticket.path == dir => claims.push(Claim::Team { team: id.clone() }),
            _ => {}
        }
    }
    for (&session, row) in state.sessions.open() {
        if row.dir.as_ref() == Some(dir) {
            claims.push(Claim::Session { session });
        }
    }
    // The same hold a removal meets (`teardown::folder_held`): a launch
    // admitted there may cross into the folder at any moment.
    for (&attempt, row) in &state.attempts {
        if row.dir.as_ref() == Some(dir) {
            claims.push(Claim::Launch { attempt });
        }
    }
    for (&op, row) in &state.ops {
        let scope = row.scope();
        if scope.destination.as_ref() == Some(dir) || create::holds_folder(row, |held| held == dir) {
            claims.push(Claim::Creation { op });
        } else if scope.leaving.contains(dir) || matches!(&row.kind, Kind::Teardown(t) if t.removals.iter().any(|removal| &removal.path == dir)) {
            claims.push(Claim::Removal { op });
        }
    }
    if state.usage.unknown() && !claims.iter().any(|claim| matches!(claim, Claim::Team { .. } | Claim::Creation { .. } | Claim::Removal { .. })) {
        claims.push(Claim::UsageUnknown);
    }
    claims
}

/// A listing can only offer removal while the machine can account for
/// every place in use. The worker takes another snapshot on dispatch.
pub fn unheld_protection(state: &State, repo: &Dir) -> Option<crate::domain::doors::Protection> {
    if !state.boot.cleans() || state.sessions_down || state.usage.unknown()
        || !state.world.folders().any(|folder| &folder.path == repo)
    {
        return None;
    }
    Some(super::managed::projects(state, super::managed::protected(state, None).into_iter().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::machine::{update, Event, Load};
    use crate::domain::world::{DeckFacts, PaneFacts, TeamAtFacts, TeamFacts, WorkspaceFacts};

    fn ws() -> WorkspaceId {
        WorkspaceId("ws-a".into())
    }

    fn team(name: &str) -> TeamId {
        TeamId(format!("team-{name}"))
    }

    /// team-1 alone in /wt/kd-app-1 with pane 1; team-2 and team-3 sharing
    /// /wt/shared, each with one pane; team-r in the root with pane 4.
    fn booted() -> State {
        let attached = |cwd: &str, branch: Option<&str>| TeamAtFacts::Attached { cwd: Dir::new(cwd), branch: branch.map(str::to_owned) };
        let pane = |n: u64, name: &str| PaneFacts { start: None, id: PaneId(n), team: team(name), remote: false, suspended: false };
        let deck = DeckFacts {
            workspaces: vec![WorkspaceFacts {
                folders: None,
                mark: None,
                id: ws(),
                name: "app".into(),
                cwd: Dir::new("/repo"),
                worktree_base: Some(Dir::new("/wt")),
                archived: false,
                archiving: false,
                repo: None,
                teams: vec![
                    TeamFacts { common: None, id: team("1"), at: attached("/wt/kd-app-1", Some("kd/app/1")) },
                    TeamFacts { common: None, id: team("2"), at: attached("/wt/shared", None) },
                    TeamFacts { common: None, id: team("3"), at: attached("/wt/shared", None) },
                    TeamFacts { common: None, id: team("r"), at: attached("/repo", None) },
                ],
                panes: vec![pane(1, "1"), pane(2, "2"), pane(3, "3"), pane(4, "r")],
            }],
        };
        let mut state = crate::domain::machine::State::start(Vec::new());
        state.receipts.push(super::super::tests::owned(1));
        let next = update(&state, Event::Handshake { ask: crate::domain::ids::AskId(1), deck, load: Load::Loaded, starts: None });
        next.state.expect("booted")
    }

    #[test]
    fn a_disband_offers_its_own_folder_but_never_the_root_or_one_another_team_keeps() {
        let mut state = booted();
        let mut previous = state.receipts[0].clone();
        previous.team = team("old");
        state.receipts[0].ticket.repo = Dir::new("/second");
        state.receipts.push(previous);
        let own = preview(&state, &Intent::Disband { workspace: ws(), team: team("1"), consent: Default::default() });
        assert_eq!(own.folders.iter().map(|folder| folder.path.clone()).collect::<Vec<_>>(), [Dir::new("/wt/kd-app-1")]);
        assert_eq!(own.folders[0].repo, Dir::new("/second"));
        assert_eq!(own.folders[0].branch.as_deref(), Some("kd/app/1"));
        assert_eq!(own.stops, [PaneId(1)]);
        let shared = preview(&state, &Intent::Disband { workspace: ws(), team: team("2"), consent: Default::default() });
        assert!(shared.folders.is_empty(), "team-3 stays in /wt/shared");
        let root = preview(&state, &Intent::Disband { workspace: ws(), team: team("r"), consent: Default::default() });
        assert!(root.folders.is_empty(), "the root is never a deletion target");
        let everything = preview(&state, &Intent::CloseWorkspace { workspace: ws(), consent: Default::default() });
        let paths: Vec<_> = everything.folders.iter().map(|folder| folder.path.as_str().to_owned()).collect();
        assert_eq!(paths, ["/wt/kd-app-1"], "a shared external checkout is never offered");
        state.receipts.remove(0);
        assert!(disband_offer(&state, &ws(), &team("1")).folders.is_empty());
    }

    #[test]
    fn closing_the_last_member_offers_the_disband_beside_it() {
        let state = booted();
        let last = preview(&state, &Intent::CloseAgent { workspace: ws(), pane: PaneId(1), consent: Default::default() });
        let (with, disband) = last.last_of.expect("the last member");
        assert_eq!(with, team("1"));
        assert_eq!(disband.folders.len(), 1);
        assert!(last.folders.is_empty(), "closing the agent alone deletes nothing");
    }

    #[test]
    fn the_hint_and_a_typed_place_meet_the_same_rule() {
        let state = booted();
        assert_eq!(suggest(&state, &ws(), None, 1), Some((2, Place { path: Dir::new("/wt/kd-app-2"), branch: "kd/app/2".into() })));
        let taken = Place { path: Dir::new("/wt/kd-app-1"), branch: "other".into() };
        assert_eq!(check(&state, &ws(), None, &taken), Some(PlaceHeld::Team));
        let branch = Place { path: Dir::new("/wt/new"), branch: "kd/app/1".into() };
        assert_eq!(check(&state, &ws(), None, &branch), Some(PlaceHeld::Team), "the branch is the place's key too");
        let free = Place { path: Dir::new("/wt/new"), branch: "new".into() };
        assert_eq!(check(&state, &ws(), None, &free), None);
    }

    #[test]
    fn a_shared_folder_names_every_team_in_it() {
        let state = booted();
        assert_eq!(claims(&state, &Dir::new("/wt/shared/")), [Claim::Team { team: team("2") }, Claim::Team { team: team("3") }]);
        assert!(claims(&state, &Dir::new("/wt/nobody")).is_empty());
    }
}
