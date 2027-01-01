//! Permission to write an existing checkout is issued once, to the page
//! holding this AddTeam, after the deck has finished preparing all seats.
use super::{answer_op, finish, Answer, Cmd, Create, Fx, Kind, Outcome, Refusal, Site, State, TeamPlace, WorkspaceId};
use crate::domain::{
    ids::{AskId, CommandId},
    machine::{
        queries::{
            CheckedTeamTarget, ExistingTeamTarget, FolderUsageDisk, FolderUsageRead, LocationUser,
            TeamTargetPreview, TeamTargetRequest,
        },
        Sent,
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
        Site::Root | Site::Existing { .. } | Site::New { .. } => TeamShareCheck::TargetChanged,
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

impl Create {
    pub(crate) fn select_target(&mut self, state: &State, workspace: &WorkspaceId) -> Result<(), Refusal> {
        let request = match &self.site {
            Site::New { .. } => return Ok(()),
            Site::Checked { checked, users, share } => {
                if &checked.request.workspace != workspace || checked.request.team.is_some() || checked.previous.is_some() {
                    return Err(Refusal::WorkspaceChanged);
                }
                if !users.is_empty() && !share {
                    return Err(Refusal::LocationHeld);
                }
                checked.request.clone()
            }
            site => {
                let ws = &state.world.workspaces[workspace];
                if !ws.additional.is_empty() {
                    return Err(Refusal::WorkspaceChanged);
                }
                let root = state.plugin_roots().0.get(workspace).ok_or(Refusal::WorkspaceChanged)?;
                TeamTargetRequest {
                    workspace: workspace.clone(), instance: root.instance.clone(), team: None,
                    folder_id: ws.primary.id.clone(),
                    target: if let Site::Existing { cwd } = site {
                        ExistingTeamTarget::Directory { path: cwd.clone() }
                    } else {
                        ExistingTeamTarget::Main
                    },
                }
            }
        };
        request.source(state)?;
        self.selection = Some(Box::new(Selection { request, page: state.page, granted: None }));
        Ok(())
    }

    pub(crate) fn accepts_receipt(&self, page: u64, cmd: &Cmd, outcome: &Outcome) -> bool {
        let Some(selection) = &self.selection else { return true };
        if matches!(outcome, Outcome::Rejected { .. }) { return true; }
        if selection.granted.is_none() { return false; }
        match (cmd, outcome) {
            (Cmd::AddTeam { place: TeamPlace::Checking { replay: Some(_), .. }, .. },
                Outcome::Unchanged { revision: Some(_) }) => selection.page != page,
            (Cmd::AddTeam { members, .. }, Outcome::Seated { revision: Some(_), panes, .. }) =>
                selection.page == page && panes.len() == members.len(),
            (Cmd::AddTeam { members, .. }, Outcome::Applied { revision: Some(_) }) =>
                selection.page == page && members.is_empty(),
            _ => false,
        }
    }

    pub(crate) fn replay_target(&self, sent: &mut [Sent]) {
        let Some(selection) = &self.selection else { return };
        for step in sent {
            if let Cmd::AddTeam { place: TeamPlace::Checking { replay, .. }, .. } = &mut step.cmd {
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
        let Kind::Create(create) = &op.kind else { return None };
        let selection = create.selection.as_ref()?;
        let sent = op.sent.get(id.index as usize)?;
        let Cmd::AddTeam { workspace, team, place: TeamPlace::Checking { replay: None, .. }, .. } = &sent.cmd else {
            return None;
        };
        let request = &selection.request;
        (selection.granted.is_none() && !create.abandoned && !sent.answered()
            && selection.page == self.page && read.current(self)
            && workspace == &read.workspace && team == &create.team
            && request.workspace == read.workspace && request.instance == read.instance
            && request.folder_id == read.folder_id).then_some(request)
    }
}

pub(crate) fn begin_target(state: &mut State, ask: AskId, id: CommandId, read: &FolderUsageRead, disk: &FolderUsageDisk, fx: &mut Fx) {
    let Some(request) = state.pending_target(id, read) else {
        return fx.answer(ask, Answer::refused(Refusal::WorkspaceChanged));
    };
    let preview = read.target_preview(state, None, request.target.clone(), disk);
    let Kind::Create(create) = &state.ops[&id.op].kind else { return };
    let result = match preview {
        TeamTargetPreview::Ready { checked, users, .. } => {
            let agreed = match &create.site {
                Site::Checked { checked: shown, users: displayed, share } =>
                    shown == &checked && displayed == &users && (users.is_empty() || *share),
                Site::Root | Site::Existing { .. } => users.is_empty(),
                Site::New { .. } => false,
            };
            // A second writer cannot treat a seat awaiting Saved as free.
            let held = state.ops.values().filter_map(super::create_of)
                .filter_map(|other| other.selection.as_ref()?.granted.as_ref())
                .any(|other| checked.overlaps(other));
            if held || !agreed {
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
            let Kind::Create(create) = &mut op.kind else { return };
            create.selection.as_mut().expect("pending selection").granted = Some(checked);
            fx.answer(ask, Answer::TeamTarget { op: id.op, destination });
        }
        Err(reason) => {
            fx.answer(ask, Answer::refused(reason.clone()));
            answer_op(op, fx, Answer::refused(reason));
            finish(state, id.op);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{command::TeamBinding, dir::Dir, ids::TeamId, machine::queries::FolderUser};

    #[test]
    fn share_confirmation_covers_the_user_set_even_if_everyone_leaves() {
        let cwd = Dir::new("/repo");
        let workspace = WorkspaceId("web".into());
        let checked = Box::new(CheckedTeamTarget {
            request: TeamTargetRequest {
                workspace: workspace.clone(), instance: "web#1".into(), team: None, folder_id: "root".into(),
                target: ExistingTeamTarget::Main,
            },
            previous: None, folder: cwd.clone(), resolved_folder: cwd.clone(),
            directory_key: None, directory_identity: None, binding: TeamBinding::Legacy,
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
