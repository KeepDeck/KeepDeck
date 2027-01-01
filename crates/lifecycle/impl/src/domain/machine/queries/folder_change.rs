//! A read-only preview. Even a verified move needs fresh evidence and
//! consent before it can change a binding.
use super::{
    FolderUsage, FolderUsageDisk, FolderUsageRead, FolderUser, Refusal, State, WorkspaceId,
};
use crate::domain::dir::Dir;
use crate::domain::doors::{FolderCheck, Inspection, LinkedKey, Observations};
use crate::domain::machine::project;
use crate::domain::world::{GitIdentity, ProjectFolder, SessionOrigin};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum FolderChange {
    Same,
    Refused { refusal: Refusal },
    UsageUnknown { users: Vec<FolderUser> },
    Plan { plan: Box<FolderChangePlan> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum FolderChangeAction {
    Relink,
    Replace,
    Add,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct FolderChangeSource {
    pub key: String,
    pub resolved: Dir,
    pub identity: Option<String>,
    pub git: Option<GitIdentity>,
    pub linked_keys: BTreeMap<Dir, LinkedKey>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct FolderChangePlan {
    #[ts(type = "number")]
    pub page: u64,
    pub seq: u32,
    pub workspace: WorkspaceId,
    pub instance: String,
    pub from: ProjectFolder,
    /// Legacy bindings may have neither directory nor repository stamps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previous: Option<FolderChangeSource>,
    pub selected: ProjectFolder,
    pub resolved: Dir,
    pub selected_key: String,
    pub linked_keys: BTreeMap<Dir, LinkedKey>,
    pub action: FolderChangeAction,
    pub users: Vec<FolderUser>,
    pub previous_linked: Vec<Dir>,
    pub linked: Vec<Dir>,
}

pub struct ChangeCheck<'a> {
    read: &'a FolderUsageRead,
    from: ProjectFolder,
    pending: Box<project::Pending>,
}

impl FolderUsageRead {
    pub fn change_check(
        &self,
        state: &State,
        mut from: ProjectFolder,
        path: String,
    ) -> Result<ChangeCheck<'_>, Refusal> {
        from.common = None;
        if !self.current(state) || self.folder_id != from.id {
            return Err(Refusal::WorkspaceChanged);
        }
        let pending = project::add(
            state,
            &self.workspace,
            self.page,
            self.instance.clone(),
            path,
            None,
        )?;
        let folder = state.world.workspaces[&self.workspace]
            .folder(Some(&from.id))
            .ok_or(Refusal::WorkspaceChanged)?;
        if folder.path != from.path
            || folder.identity != from.identity
            || folder.git_identity != from.git_identity
            || folder.session_origins != from.session_origins
        {
            return Err(Refusal::WorkspaceChanged);
        }
        if project::detaching(state, &self.workspace) {
            return Err(Refusal::Busy);
        }
        Ok(ChangeCheck::held(self, from, pending))
    }
}

impl<'a> ChangeCheck<'a> {
    pub(in crate::domain::machine) fn held(
        read: &'a FolderUsageRead,
        from: ProjectFolder,
        pending: Box<project::Pending>,
    ) -> Self {
        Self {
            read,
            from,
            pending,
        }
    }

    pub fn candidate(&self) -> &FolderCheck {
        &self.pending.check
    }

    pub fn answer(
        self,
        state: &State,
        disk: &FolderUsageDisk,
        inspection: Inspection,
        worktree_links: &BTreeMap<Dir, Dir>,
    ) -> Result<FolderChange, Refusal> {
        let read = self.read;
        if !read.current(state) {
            return Err(Refusal::WorkspaceChanged);
        }
        let facts = inspection.map_err(project::inspection_refusal)?;
        let mut selection = project::validate(
            state,
            &read.workspace,
            &self.pending,
            &facts,
            Some(&self.from.id),
        )?;
        let mut selected = selection.pop().expect("single selection");
        let row = &facts.selected[0];
        let folder = state.world.workspaces[&read.workspace]
            .folder(Some(&self.from.id))
            .expect("checked binding");
        let unavailable = || Refusal::FolderUnavailable {
            path: row.path.as_str().to_owned(),
        };
        if row.path == folder.path || facts.known_keys.get(&folder.path) == Some(&row.key) {
            if folder.identity.is_some() && folder.identity != row.identity
                || folder.git_identity.is_some() && folder.git_identity != row.git
            {
                return Err(unavailable());
            }
            return Ok(FolderChange::Same);
        }

        if facts.linked.iter().any(|tree| row.resolved.contains(tree)) {
            return Err(Refusal::LocationHeld);
        }
        let moved = folder.identity.as_ref().is_some_and(|id| !id.is_empty())
            && folder.identity == row.identity;
        if moved {
            if !verified_move(state, folder, &facts, worktree_links) {
                return Err(unavailable());
            }
            selected.id.clone_from(&folder.id);
        }
        let usage = if moved {
            read.usage(state, disk, Some(&selected), Some(&facts))
        } else {
            read.answer(state, disk)
        };
        let (action, users) = match usage {
            FolderUsage::Missing => return Err(Refusal::WorkspaceChanged),
            FolderUsage::Unknown { users } => return Ok(FolderChange::UsageUnknown { users }),
            FolderUsage::InUse { users } => (FolderChangeAction::Add, users),
            FolderUsage::Free => (FolderChangeAction::Replace, Vec::new()),
        };
        if moved {
            // A pane can bind after the move. Once closed, its pane id is
            // gone from the journal, so wait for a stable conversation key.
            if users.iter().any(|user| matches!(user, FolderUser::Pane { conversation: None, .. })) {
                return Ok(FolderChange::UsageUnknown { users });
            }
            let origins: Vec<_> = users.iter()
                .filter_map(FolderUser::recorded_start)
                .map(|(key, cwd)| SessionOrigin { conversation: key.clone(), cwd: cwd.clone() })
                .collect();
            if !origins.is_empty() || folder.session_origins.is_some() {
                selected.session_origins = Some(origins);
            }
        }
        let linked = |facts: &Observations| {
            // Plain selections also see other repositories' registrations.
            if facts.selected.first().is_some_and(|row| row.git.is_some()) {
                facts.linked.clone()
            } else {
                Vec::new()
            }
        };
        let keys = |facts: &Observations| {
            facts
                .linked_ids
                .iter()
                .map(|(path, id)| (path.clone(), id.key()))
                .collect()
        };
        let previous = disk.inspection.as_ref().filter(|_| !moved);
        Ok(FolderChange::Plan {
            plan: Box::new(FolderChangePlan {
                page: read.page,
                seq: read.seq,
                workspace: read.workspace.clone(),
                instance: read.instance.clone(),
                from: self.from,
                previous: previous.map(|source| {
                    let row = &source.selected[0]; // usage verified the source
                    FolderChangeSource {
                        key: row.directory_key(),
                        resolved: row.resolved.clone(),
                        identity: row.identity.clone(),
                        git: row.git.clone(),
                        linked_keys: keys(source),
                    }
                }),
                selected,
                resolved: row.resolved.clone(),
                selected_key: row.directory_key(),
                linked_keys: keys(&facts),
                action: if moved {
                    FolderChangeAction::Relink
                } else {
                    action
                },
                users,
                previous_linked: previous.map(linked).unwrap_or_default(),
                linked: linked(&facts),
            }),
        })
    }
}

fn verified_move(
    state: &State,
    folder: &ProjectFolder,
    facts: &Observations,
    worktree_links: &BTreeMap<Dir, Dir>,
) -> bool {
    let row = &facts.selected[0];
    match (&folder.git_identity, &row.git) {
        (None, None) if folder.common.is_none() => {}
        (Some(old), Some(new))
            if old.root == folder.path
                && new.root == row.resolved
                && old.identity.as_ref().is_some_and(|id| !id.is_empty())
                && old.identity == new.identity
                && facts
                    .linked
                    .iter()
                    .all(|tree| facts.linked_ids.contains_key(tree))
                // A saved start can point into an external checkout with
                // no receipt. Require a verified link back to its exact root.
                && worktree_links
                    .iter()
                    .filter(|(_, common)| *common == &new.common)
                    .all(|(root, _)| facts.linked.contains(root)) => {}
        _ => return false,
    }

    // A vanished registration is absent even from a complete Git inventory.
    // A replacement at its old path must match both objects in the receipt.
    state
        .receipts
        .iter()
        .filter(|r| {
            // A ticket keeps its original path across a move and can
            // also name an alias or a subdirectory of this checkout.
            r.ticket.repo == folder.path
                || r.ticket.plan.as_ref().is_some_and(|plan| {
                    plan.root_id == row.key
                        || folder
                            .git_identity
                            .as_ref()
                            .is_some_and(|old| old.common == plan.common)
                })
        })
        .all(|receipt| {
            let ticket = &receipt.ticket;
            let (Some(plan), Some(birth)) = (&ticket.plan, &ticket.birth) else {
                return false;
            };
            facts.linked.contains(&plan.destination)
                && facts.linked_ids.get(&plan.destination).is_some_and(|id| {
                    id.checkout.created.is_some()
                        && id.admin.created.is_some()
                        && id.checkout == birth.checkout
                        && id.admin == birth.admin
                })
        })
}
