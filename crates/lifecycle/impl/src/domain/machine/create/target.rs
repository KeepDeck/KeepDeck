//! Permission to write an existing checkout is issued once, to the page
//! holding this command, after the deck has prepared any new seats.
use super::{answer_op, finish, Answer, Cmd, Create, Fx, Kind, Minted, Op, OpId, Outcome, Refusal, Site, State, TeamAt, TeamId, TeamPlace, WorkspaceId};
use crate::domain::{
    ids::{AskId, CommandId},
    machine::{
        queries::{
            CheckedTeamTarget, ExistingTeamTarget, FolderUsageDisk, FolderUsageRead, LocationUser,
            TeamTargetPreview, TeamTargetRequest,
        },
        roots, Sent,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum TeamShareCheck {
    Allowed { site: Site },
    Required {
        confirmation: String,
        checked: Box<CheckedTeamTarget>,
        users: Vec<LocationUser>,
    },
    TargetChanged,
}

/// Match a command's explicit consent against the offered checkout and all
/// its users. The caller still sends this same selection through begin_target.
pub fn check_team_share(
    site: Site,
    shared: bool,
    presented: Option<&str>,
    fingerprint: impl FnOnce(&[u8]) -> String,
) -> TeamShareCheck {
    match site {
        site @ Site::New { .. } if presented.is_none() => TeamShareCheck::Allowed { site },
        Site::Checked { checked, users, .. } => {
            if checked.request.attaching() || checked.attach.is_some() {
                return TeamShareCheck::TargetChanged;
            }
            if !users.is_empty() || presented.is_some() {
                let Some(snapshot) = share_snapshot(&checked, &users) else {
                    return TeamShareCheck::TargetChanged;
                };
                let confirmation = fingerprint(&snapshot);
                if !shared || presented != Some(confirmation.as_str()) {
                    return TeamShareCheck::Required { confirmation, checked, users };
                }
            }
            TeamShareCheck::Allowed { site: Site::Checked { checked, users, share: shared } }
        }
        Site::Existing { .. } | Site::New { .. } => TeamShareCheck::TargetChanged,
    }
}

fn share_snapshot(checked: &CheckedTeamTarget, users: &[LocationUser]) -> Option<Vec<u8>> {
    // Ordering can change between readings without changing who uses the directory.
    let mut users = users
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    users.sort_unstable();
    serde_json::to_vec(&(checked, users)).ok()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Selection {
    pub request: TeamTargetRequest,
    page: u64,
    pub granted: Option<Box<CheckedTeamTarget>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetChange {
    pub team: TeamId,
    site: Site,
    selection: Selection,
}

impl Selection {
    fn new(state: &State, workspace: &WorkspaceId, team: Option<&TeamId>, site: &Site) -> Result<Self, Refusal> {
        let request = match site {
            Site::Checked { checked, users, share } => {
                if &checked.request.workspace != workspace || checked.request.team.as_ref() != team
                    || checked.previous.is_some() != team.is_some()
                    || checked.request.attaching() != checked.attach.is_some() {
                    return Err(Refusal::WorkspaceChanged);
                }
                if !users.is_empty() && !share {
                    return Err(Refusal::LocationHeld);
                }
                checked.request.clone()
            }
            Site::Existing { cwd } if team.is_none() => {
                let root = state.plugin_roots().0.get(workspace).ok_or(Refusal::WorkspaceChanged)?;
                let folder = state.world.workspaces[workspace].folder_at(cwd).ok_or(Refusal::WorkspaceChanged)?;
                TeamTargetRequest {
                    workspace: workspace.clone(), instance: root.instance.clone(), team: None,
                    folder_id: folder.id.clone(), target: ExistingTeamTarget::Main,
                }
            }
            Site::Existing { .. } | Site::New { .. } => return Err(Refusal::WorkspaceChanged),
        };
        request.path(state)?;
        Ok(Self { request, page: state.page, granted: None })
    }

    pub(super) fn place(&self, site: &Site) -> TeamPlace {
        TeamPlace::Checking {
            attach: match site {
                Site::Checked { checked, .. } => checked.attach.clone(),
                _ => None,
            },
            folder_id: self.request.folder_id.clone(), instance: self.request.instance.clone(), replay: None,
        }
    }
}

impl Create {
    pub(crate) fn select_target(&mut self, state: &State, workspace: &WorkspaceId) -> Result<(), Refusal> {
        match &self.site {
            Some(site @ (Site::Existing { .. } | Site::Checked { .. })) => {
                self.selection = Some(Box::new(Selection::new(state, workspace, None, site)?));
                Ok(())
            }
            Some(Site::New { .. }) | None => self.check_source(state, workspace),
        }
    }

    /// The project folder behind a place no disk check has confirmed: the one
    /// a new worktree is made from, or the one named by its path. There is
    /// none to fall back on.
    pub(crate) fn check_source(&self, state: &State, workspace: &WorkspaceId) -> Result<(), Refusal> {
        let ws = &state.world.workspaces[workspace];
        let folder = match &self.site {
            Some(Site::New { source, .. }) => {
                // A page that sends no start facts names no instance to compare.
                let bound = state.starts.facts.is_none() || roots::live_binding(state, workspace, &source.instance);
                ws.folder(&source.folder_id).filter(|_| bound)
            }
            Some(Site::Existing { cwd }) => ws.folder_at(cwd),
            Some(Site::Checked { .. }) | None => None,
        };
        folder.map(|_| ()).ok_or(Refusal::WorkspaceChanged)
    }
}

/// A migrated team may lack its source. Confirming that same directory
/// can supply the missing evidence, never replace a known checkout.
fn change_allowed(state: &State, checked: &CheckedTeamTarget) -> bool {
    let (Some(team), Some(previous)) = (&checked.request.team, &checked.previous) else { return true };
    if previous.cwd != checked.cwd {
        return true;
    }
    let workspace = &checked.request.workspace;
    let current = state.starts.facts.as_ref()
        .and_then(|facts| facts.workspaces.get(workspace)?.teams.get(team));
    if current.is_none_or(|at| at.source.is_some()) {
        return false;
    }
    let registration = checked.git.as_ref().and_then(|git| git.registration.as_ref());
    // A branch can be renamed. Even a receipt that no longer authorizes
    // removal can contradict the identity now found at the old address.
    !state.receipts.iter().any(|receipt| {
        &receipt.workspace == workspace && &receipt.team == team
            && (receipt.ticket.path == previous.cwd || receipt.ticket.path == checked.resolved
                || receipt.ticket.plan.as_ref().is_some_and(|plan| plan.destination == checked.resolved))
            && receipt.ticket.birth.as_deref().is_some_and(|birth| Some(&super::birth_key(birth)) != registration)
    })
}

impl TargetChange {
    pub(crate) fn plan(state: &State, ask: AskId, workspace: WorkspaceId, team: TeamId, site: Site) -> Result<Op, Refusal> {
        let selection = Selection::new(state, &workspace, Some(&team), &site)?;
        let Site::Checked { checked, .. } = &site else { return Err(Refusal::WorkspaceChanged) };
        let previous = checked.previous.as_ref().ok_or(Refusal::WorkspaceChanged)?;
        if !change_allowed(state, checked) {
            return Err(Refusal::Changed);
        }
        let cmd = Cmd::ChangeTeamTarget {
            workspace: workspace.clone(), team: team.clone(), place: selection.place(&site), previous: Box::new(previous.clone()),
        };
        let mut op = Op::new(workspace, ask, false, Kind::ChangeTeamTarget(Box::new(Self { team, site, selection })));
        op.send(cmd);
        Ok(op)
    }

    pub(crate) fn granted(&self) -> Option<&CheckedTeamTarget> {
        self.selection.granted.as_deref()
    }
}

impl Kind {
    pub(crate) fn target_selection(&self) -> Option<(&Selection, &Site)> {
        match self {
            Kind::Create(create) => Some((create.selection.as_deref()?, create.site.as_ref()?)),
            Kind::ChangeTeamTarget(change) => Some((&change.selection, &change.site)),
            _ => None,
        }
    }

    pub(crate) fn accepts_receipt(&self, page: u64, cmd: &Cmd, outcome: &Outcome) -> bool {
        let Some((selection, _)) = self.target_selection() else { return true };
        if matches!(outcome, Outcome::Rejected { .. }) { return true; }
        if selection.granted.is_none() { return false; }
        match (cmd, outcome) {
            (Cmd::AddTeam { place: TeamPlace::Checking { replay: Some(_), .. }, .. }
                | Cmd::ChangeTeamTarget { place: TeamPlace::Checking { replay: Some(_), .. }, .. },
                Outcome::Unchanged { revision: Some(_) }) => selection.page != page,
            (Cmd::ChangeTeamTarget { .. }, Outcome::Applied { revision: Some(_) }) => selection.page == page,
            (Cmd::AddTeam { members, .. }, Outcome::Seated { revision: Some(_), panes, .. }) =>
                selection.page == page && panes.len() == members.len(),
            (Cmd::AddTeam { members, .. }, Outcome::Applied { revision: Some(_) }) =>
                selection.page == page && members.is_empty(),
            _ => false,
        }
    }

    pub(crate) fn replay_target(&self, sent: &mut [Sent]) {
        let Some((selection, _)) = self.target_selection() else { return };
        for step in sent {
            if let Cmd::AddTeam { place: TeamPlace::Checking { replay, .. }, .. }
                | Cmd::ChangeTeamTarget { place: TeamPlace::Checking { replay, .. }, .. } = &mut step.cmd {
                *replay = selection.granted.as_ref().map(|checked| Box::new(checked.destination()));
                step.outcome = None;
                step.needs_receipt = false;
            }
        }
    }
}

impl State {
    pub fn pending_target(&self, id: CommandId, read: &FolderUsageRead) -> Option<&TeamTargetRequest> {
        let op = self.ops.get(&id.op)?;
        let (selection, _) = op.kind.target_selection()?;
        let sent = op.sent.get(id.index as usize)?;
        let request = &selection.request;
        let team = match &op.kind {
            Kind::Create(create) if !create.abandoned => &create.team,
            Kind::ChangeTeamTarget(change) => &change.team,
            _ => return None,
        };
        let (Cmd::AddTeam { workspace, team: owner, place: TeamPlace::Checking { replay: None, .. }, .. }
            | Cmd::ChangeTeamTarget { workspace, team: owner, place: TeamPlace::Checking { replay: None, .. }, .. }) = &sent.cmd else {
            return None;
        };
        (selection.granted.is_none() && !sent.answered()
            && selection.page == self.page && read.current(self)
            && workspace == &read.workspace && team == owner
            && request.workspace == read.workspace && request.instance == read.instance
            && request.folder_id == read.folder_id).then_some(request)
    }
}

pub(crate) fn begin_target(state: &mut State, ask: AskId, id: CommandId, read: &FolderUsageRead, disk: &FolderUsageDisk, fx: &mut Fx) {
    let Some(request) = state.pending_target(id, read) else {
        return fx.answer(ask, Answer::refused(Refusal::WorkspaceChanged));
    };
    let preview = read.target_preview(state, request.team.clone(), request.target.clone(), disk);
    let (_, site) = state.ops[&id.op].kind.target_selection().expect("pending selection");
    let result = match preview {
        TeamTargetPreview::Ready { checked, users, .. } => {
            let agreed = match site {
                Site::Checked { checked: shown, users: displayed, share } =>
                    shown == &checked && displayed == &users && (users.is_empty() || *share),
                Site::Existing { .. } => users.is_empty(),
                Site::New { .. } => false,
            };
            // Both creation and a move hold the checkout until Saved.
            let held = state.ops.values()
                .filter_map(|op| op.kind.target_selection())
                .filter_map(|(selection, _)| selection.granted.as_deref())
                .any(|other| checked.overlaps(other));
            let writing = request.team.is_some() && state.writers.values()
                .filter_map(|writer| writer.dir.as_ref()).any(|dir| checked.holds_write(dir));
            if !change_allowed(state, &checked) {
                Err(Refusal::Changed)
            } else if held || writing || !agreed {
                Err(Refusal::LocationHeld)
            } else {
                Ok(checked)
            }
        }
        TeamTargetPreview::UsageUnknown { .. } => Err(Refusal::LocationHeld),
        TeamTargetPreview::Refused { refusal } => Err(refusal),
    };
    let op = state.ops.get_mut(&id.op).expect("pending team");
    match result {
        Ok(checked) => {
            let destination = Box::new(checked.destination());
            let selection = match &mut op.kind {
                Kind::Create(create) => create.selection.as_deref_mut().expect("pending selection"),
                Kind::ChangeTeamTarget(change) => &mut change.selection,
                _ => return,
            };
            selection.granted = Some(checked);
            fx.answer(ask, Answer::TeamTarget { op: id.op, destination });
        }
        Err(reason) => {
            fx.answer(ask, Answer::refused(reason.clone()));
            answer_op(op, fx, Answer::refused(reason));
            finish(state, id.op);
        }
    }
}

pub(crate) fn advance_target(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = state.ops.get_mut(&id).expect("pending change");
    let Kind::ChangeTeamTarget(change) = &op.kind else { return };
    let Some(outcome) = &op.sent[0].outcome else { return };
    if !op.all_settled(state.saved) { return; }
    let answer = if let Some(reason) = super::refused(outcome) {
        Answer::refused(reason)
    } else {
        let granted = change.granted().expect("checked receipt");
        let (destination, common) = (granted.destination(), granted.git.as_ref().map(|git| git.common.clone()));
        let team = state.world.teams.get_mut(&change.team).expect("held team");
        team.at = TeamAt::Attached { cwd: destination.cwd, branch: destination.branch };
        team.common = common;
        Answer::Accepted { op: id, minted: Minted::default() }
    };
    answer_op(op, fx, answer);
    finish(state, id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{command::TeamSource, dir::Dir, ids::TeamId, machine::queries::FolderUser};

    #[test]
    fn share_confirmation_covers_the_user_set_even_if_everyone_leaves() {
        let cwd = Dir::new("/repo");
        let workspace = WorkspaceId("web".into());
        let checked = Box::new(CheckedTeamTarget {
            request: TeamTargetRequest {
                workspace: workspace.clone(), instance: "web#1".into(), team: None, folder_id: "root".into(),
                target: ExistingTeamTarget::Main,
            },
            previous: None, attach: None, folder: cwd.clone(), resolved_folder: cwd.clone(),
            directory_key: None, directory_identity: None, source: TeamSource { folder_id: "root".into(), registration: None },
            folder_key: "1:2".into(), folder_identity: None, cwd: cwd.clone(), resolved: cwd.clone(), git: None,
        });
        let user = |id: &str| {
            let team = TeamId(id.into());
            LocationUser {
                workspace: workspace.clone(), team: Some(team.clone()),
                user: FolderUser::Team { team, path: cwd.clone() },
            }
        };
        let offered = |users, presented: Option<&str>| {
            let site = Site::Checked { checked: checked.clone(), users, share: false };
            check_team_share(site, true, presented, |snapshot| String::from_utf8_lossy(snapshot).into_owned())
        };

        let TeamShareCheck::Required { confirmation, .. } = offered(vec![user("a"), user("b")], None) else {
            panic!("an occupied directory requires a confirmation");
        };
        assert!(matches!(
            offered(vec![user("b"), user("a")], Some(&confirmation)),
            TeamShareCheck::Allowed { .. }
        ));
        let TeamShareCheck::Required { confirmation: empty, users, .. } = offered(vec![], Some(&confirmation)) else {
            panic!("the offered users have all left");
        };
        assert!(users.is_empty());
        assert!(matches!(offered(vec![], Some(&empty)), TeamShareCheck::Allowed { .. }));
    }
}
