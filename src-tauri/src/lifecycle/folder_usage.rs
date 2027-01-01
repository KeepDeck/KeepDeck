//! Join the page's current journal index to host-owned paths. The index
//! decides which conversations still exist. A path in that index alone
//! never authorizes a filesystem lookup.
use super::Lifecycle;
use crate::{journal, worktree};
use keepdeck_lifecycle::domain::{
    dir::Dir,
    doors::FolderCheck,
    ids::WorkspaceId,
    machine::{
        migration::RecordedStart,
        queries::{FolderChange, FolderUsage, FolderUsageDisk, FolderUsageRead},
        State,
    },
    model::Refusal,
    world::ProjectFolder,
};
use std::collections::BTreeSet;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredStart {
    e: String,
    v: u32,
    ws_id: WorkspaceId,
    record: RecordedStart,
}

/// Check provenance only. No replay of seals, deletes or other events here.
fn journal_paths(read: &FolderUsageRead, paths: &mut BTreeSet<Dir>) -> bool {
    let Ok(lines) = journal::journal_load() else {
        return false;
    };
    let mut confirmed = read.journal_lines == Some(lines.len());
    let mut wanted: BTreeSet<_> = read
        .history
        .records
        .get(&read.workspace)
        .into_iter()
        .flatten()
        .map(|r| (r.agent.clone(), r.session_id.clone(), r.cwd.clone()))
        .collect();
    for line in lines {
        if wanted.is_empty() {
            break;
        }
        let Ok(start) = serde_json::from_str::<StoredStart>(&line) else {
            continue;
        };
        if start.v != 1
            || !matches!(start.e.as_str(), "bound" | "record")
            || start.ws_id != read.workspace
        {
            continue;
        }
        let RecordedStart {
            agent,
            session_id,
            cwd,
            ..
        } = start.record;
        let key = (agent, session_id, cwd);
        if wanted.remove(&key) {
            let (_, _, cwd) = key;
            let path = Dir::new(&cwd);
            if path.as_str().trim_end_matches('/') == cwd.trim_end_matches('/') {
                paths.insert(path);
            } else {
                confirmed = false;
            }
        }
    }
    confirmed && wanted.is_empty()
}

pub(super) fn read_usage(lifecycle: &Lifecycle, read: &FolderUsageRead) -> FolderUsage {
    let states = lifecycle.requester().machine().state();
    let at = states.borrow().clone();
    let state = &at.value;
    if !read.current(state) {
        return FolderUsage::Unknown { users: Vec::new() };
    }
    let answer = read.answer(state, &usage_disk(lifecycle, read, state));
    if states.has_changed().is_err() || states.borrow().version != at.version {
        return FolderUsage::Unknown { users: Vec::new() };
    }
    answer
}

pub(super) fn preview_change(
    lifecycle: &Lifecycle,
    read: &FolderUsageRead,
    from: ProjectFolder,
    path: String,
) -> FolderChange {
    let states = lifecycle.requester().machine().state();
    let at = states.borrow().clone();
    let state = &at.value;
    let answer = read.change_check(state, from, path).and_then(|check| {
        let disk = usage_disk(lifecycle, read, state);
        let candidate = lifecycle.doors().inspect_project(check.candidate());
        check.answer(state, &disk, candidate)
    });
    if states.has_changed().is_err() || states.borrow().version != at.version {
        return FolderChange::Refused {
            refusal: Refusal::WorkspaceChanged,
        };
    }
    answer.unwrap_or_else(|refusal| FolderChange::Refused { refusal })
}

fn usage_disk(lifecycle: &Lifecycle, read: &FolderUsageRead, state: &State) -> FolderUsageDisk {
    let world = &state.world;
    let folder = world
        .workspaces
        .get(&read.workspace)
        .and_then(|ws| ws.folder(Some(&read.folder_id)));
    let mut paths: BTreeSet<_> = world
        .teams
        .values()
        .filter(|team| team.workspace == read.workspace)
        .filter_map(|team| team.at.folder().cloned())
        .chain(
            world
                .panes
                .values()
                .filter(|pane| pane.workspace == read.workspace)
                .filter_map(|pane| pane.start.clone()),
        )
        .collect();
    let confirmed = journal_paths(read, &mut paths);
    let resolved = paths
        .into_iter()
        .filter_map(|path| worktree::resolved(&path).ok().map(|real| (path, real)))
        .collect();
    let inspection = folder.and_then(|folder| {
        lifecycle
            .doors()
            .inspect_project(&FolderCheck {
                paths: vec![folder.path.clone()],
                known: world.folders().cloned().collect(),
                bases: Vec::new(),
            })
            .ok()
    });
    FolderUsageDisk {
        inspection,
        resolved,
        journal_confirmed: confirmed,
    }
}
