//! Join the page's current journal index to host-owned paths. The index
//! decides which conversations still exist. A path in that index alone
//! never authorizes a filesystem lookup.
use super::Lifecycle;
use crate::{journal, worktree};
use keepdeck_lifecycle::domain::{
    dir::Dir,
    doors::{FolderCheck, InspectionError},
    ids::{CommandId, TeamId, ProjectId},
    machine::{
        migration::RecordedStart,
        queries::{
            ExistingTeamTarget, FolderChange, FolderChangeDisk, FolderUsage, FolderUsageDisk,
            FolderUsageRead, McpTeamSite, MissingDirectory, TeamTargetPreview,
        },
        State,
    },
    model::{Refusal, SessionKey},
    session_history::JOURNAL_VERSION,
    world::ProjectFolder,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::MetadataExt,
    path::Path,
};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredStart {
    e: String,
    v: u32,
    project_id: ProjectId,
    record: RecordedStart,
}

/// Check provenance only. No replay of seals, deletes or other events here.
fn journal_paths(
    read: &FolderUsageRead,
    project: Option<&ProjectId>,
    paths: &mut BTreeSet<Dir>,
) -> bool {
    let Ok(lines) = journal::journal_load() else {
        return false;
    };
    let mut confirmed = read.journal_lines == Some(lines.len());
    let mut wanted = BTreeMap::<_, BTreeMap<_, _>>::new();
    for (id, records) in &read.history.records {
        if project.is_some_and(|project| id != project) {
            continue;
        }
        for record in records {
            let key = SessionKey {
                agent: record.agent.clone(),
                session: record.session_id.clone(),
            };
            wanted
                .entry((id.clone(), key))
                .or_default()
                .insert(record.cwd.as_str(), (&record.team_id, &record.bound_at));
        }
    }
    for line in lines.into_iter().rev() {
        if wanted.is_empty() {
            break;
        }
        let Ok(start) = serde_json::from_str::<StoredStart>(&line) else {
            continue;
        };
        if start.v != JOURNAL_VERSION
            || !matches!(start.e.as_str(), "bound" | "record")
            || project.is_some_and(|id| id != &start.project_id)
        {
            continue;
        }
        let RecordedStart {
            agent,
            session_id,
            cwd,
            team_id,
            bound_at,
            ..
        } = start.record;
        let key = (
            start.project_id,
            SessionKey {
                agent,
                session: session_id,
            },
        );
        let Some(candidates) = wanted.get_mut(&key) else {
            continue;
        };
        let matched = candidates.remove(cwd.as_str());
        let complete = candidates.is_empty();
        // Share needs the last durable binding for the key. An older line with
        // the same cwd can't confirm a newer owner or binding timestamp.
        if project.is_none() {
            confirmed &= complete && matched == Some((&team_id, &bound_at));
        }
        if project.is_none() || complete {
            wanted.remove(&key);
        }
        if matched.is_some() {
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
    let answer = read.answer(
        state,
        &usage_disk(lifecycle, read, state, Some(&read.project), folder_paths(state, read)),
    );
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
        let disk = change_disk(lifecycle, read, state, check.candidate());
        check.answer(state, &disk.usage, disk.candidate, &disk.worktree_links)
    });
    if states.has_changed().is_err() || states.borrow().version != at.version {
        return FolderChange::Refused {
            refusal: Refusal::ProjectChanged,
        };
    }
    answer.unwrap_or_else(|refusal| FolderChange::Refused { refusal })
}

pub(super) fn inspect_change(
    lifecycle: &Lifecycle,
    id: CommandId,
    read: &FolderUsageRead,
) -> Option<FolderChangeDisk> {
    let states = lifecycle.requester().machine().state();
    let at = states.borrow().clone();
    let check = at.value.folder_change_candidate(id, read)?;
    let mut disk = change_disk(lifecycle, read, &at.value, check);
    if states.has_changed().is_err() || states.borrow().version != at.version {
        disk.candidate = Err(InspectionError::Busy);
    }
    Some(disk)
}

fn change_disk(
    lifecycle: &Lifecycle,
    read: &FolderUsageRead,
    state: &State,
    check: &FolderCheck,
) -> FolderChangeDisk {
    let usage = usage_disk(lifecycle, read, state, Some(&read.project), folder_paths(state, read));
    FolderChangeDisk {
        candidate: lifecycle.doors().inspect_project(check),
        worktree_links: worktree_links(&usage),
        usage,
    }
}

// Only inspect host-confirmed starts and placements in this project. A
// dangling gitfile won't appear in the candidate's registration inventory.
fn worktree_links(disk: &FolderUsageDisk) -> BTreeMap<Dir, Dir> {
    disk.resolved
        .values()
        .filter_map(|path| {
            let (root, common) =
                keepdeck_git::operation::worktree::worktree_link(Path::new(path.as_str()))?;
            Some((Dir::new(root.to_str()?), Dir::new(common.to_str()?)))
        })
        .collect()
}

pub(super) fn inspect_target(
    lifecycle: &Lifecycle,
    id: CommandId,
    read: &FolderUsageRead,
) -> Option<FolderUsageDisk> {
    let states = lifecycle.requester().machine().state();
    let at = states.borrow().clone();
    let request = at.value.pending_target(id, read)?;
    let mut disk = usage_disk(lifecycle, read, &at.value, None, request.inspection(&at.value).ok());
    let current = states.borrow().clone();
    if states.has_changed().is_err()
        || !read.same_target_inputs(&at.value, &current.value)
        || current.value.pending_target(id, read) != Some(request)
    {
        disk.inspection = None;
    }
    Some(disk)
}

pub(super) fn preview_target(
    lifecycle: &Lifecycle,
    read: &FolderUsageRead,
    team: Option<TeamId>,
    target: ExistingTeamTarget,
) -> TeamTargetPreview {
    let states = lifecycle.requester().machine().state();
    let at = states.borrow().clone();
    let state = &at.value;
    let request = read.target_request(team.clone(), target.clone());
    let check = match request.inspection(state) {
        Ok(check) => check,
        Err(refusal) => return TeamTargetPreview::Refused { refusal },
    };
    let stale = TeamTargetPreview::Refused {
        refusal: Refusal::ProjectChanged,
    };
    if !read.current(state) {
        return stale;
    }
    let disk = usage_disk(lifecycle, read, state, None, Some(check));
    let current = states.borrow().clone();
    if states.has_changed().is_err()
        || (team.is_some() && current.version != at.version)
        || !read.same_target_inputs(state, &current.value)
    {
        return stale;
    }
    read.target_preview(&current.value, team, target, &disk)
}

pub(super) fn preview_mcp_team(
    lifecycle: &Lifecycle,
    read: &FolderUsageRead,
    folders: &[ProjectFolder],
    directory: Option<&str>,
) -> McpTeamSite {
    let states = lifecycle.requester().machine().state();
    let at = states.borrow().clone();
    let stale = || McpTeamSite::Refused { refusal: Refusal::ProjectChanged };
    let request = match read.mcp_team_request(&at.value, folders, directory) {
        Ok(request) => request,
        Err(refusal) => return McpTeamSite::Refused { refusal },
    };
    if !read.current(&at.value) {
        return stale();
    }
    let disk = usage_disk(lifecycle, read, &at.value, None, request.inspection(&at.value).ok());
    let current = states.borrow().clone();
    if states.has_changed().is_err() || !read.same_target_inputs(&at.value, &current.value) {
        return stale();
    }
    read.mcp_team_site(&current.value, request, &disk)
}

/// Where the folder the read names is attached.
fn folder_paths(state: &State, read: &FolderUsageRead) -> Option<FolderCheck> {
    let folder = state.world.projects.get(&read.project)?.folder(&read.folder_id)?;
    Some(FolderCheck {
        paths: vec![folder.path.clone()],
        known: state.world.folders().cloned().collect(),
        bases: Vec::new(),
    })
}

fn usage_disk(
    lifecycle: &Lifecycle,
    read: &FolderUsageRead,
    state: &State,
    project: Option<&ProjectId>,
    inspected: Option<FolderCheck>,
) -> FolderUsageDisk {
    let world = &state.world;
    let mut paths: BTreeSet<_> = world
        .teams
        .values()
        .filter(|team| project.is_none_or(|id| id == &team.project))
        .filter_map(|team| team.at.folder().cloned())
        .chain(
            world
                .panes
                .values()
                .filter(|pane| project.is_none_or(|id| id == &pane.project))
                .filter_map(|pane| pane.start.clone()),
        )
        .collect();
    let confirmed = journal_paths(read, project, &mut paths);
    if project.is_none() {
        paths.extend(read.share_disputed_paths(state).cloned());
    }
    let mut missing = BTreeMap::new();
    let resolved = paths
        .into_iter()
        .filter_map(|path| {
            let real = if project.is_some() {
                worktree::resolved(&path).ok()?
            } else {
                let at = Path::new(path.as_str());
                if !at.is_absolute() {
                    return None;
                }
                let resolved = match at.canonicalize() {
                    Ok(real) => real,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        let name = missing_leaf(at)?;
                        missing.insert(path, name);
                        return None;
                    }
                    Err(_) => return None,
                };
                let real = resolved.to_str()?;
                let directory = Dir::new(real);
                if directory.as_str() != real || !resolved.is_dir() {
                    return None;
                }
                directory
            };
            Some((path, real))
        })
        .collect();
    let inspection = inspected.and_then(|check| {
        let doors = lifecycle.doors();
        match project {
            Some(_) => doors.inspect_project(&check),
            None => doors.inspect_team(&check, &world.projects.get(&read.project)?.folders),
        }.ok()
    });
    FolderUsageDisk {
        inspection,
        resolved,
        missing,
        journal_confirmed: confirmed,
    }
}

// An offline ancestor and a dangling symlink can both give ENOENT.
// Verify the immediate parent and the final entry without following it.
fn missing_leaf(path: &Path) -> Option<MissingDirectory> {
    if path.to_str()?.split('/').any(|part| matches!(part, "." | "..")) {
        return None;
    }
    let parent = path.parent()?.canonicalize().ok()?;
    let candidate = parent.join(path.file_name()?);
    let metadata = parent.metadata().ok()?;
    if !metadata.is_dir()
        || candidate.symlink_metadata().err()?.kind() != std::io::ErrorKind::NotFound
    {
        return None;
    }
    let name = candidate.to_str()?;
    let dir = Dir::new(name);
    (dir.as_str() == name).then_some(MissingDirectory {
        path: dir,
        device: metadata.dev(),
    })
}
