//! The lifecycle's IPC commands, thin: each one sends an event, or requests
//! through the machine's requester, or reads the published state — and
//! decides nothing itself.

use super::Lifecycle;
use keepdeck_lifecycle::domain::command::{Outcome, Owner, Revision};
use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle::domain::doors::LinkedKey;
use keepdeck_lifecycle::domain::ids::{CommandId, OpId, PermitId, TeamId, WorkspaceId};
use keepdeck_lifecycle::domain::machine::history::{ResumeCandidate, ResumeIssue};
use keepdeck_lifecycle::domain::machine::queries::{self, Claim, FolderUsage, FolderUsageRead, Location, PlaceHeld, Preview};
use keepdeck_fsm_runtime::At;
use keepdeck_lifecycle::domain::machine::snapshot::{snapshot, Heard, Versioned};
use keepdeck_lifecycle::domain::machine::start::StartFacts;
use keepdeck_lifecycle::domain::machine::{check_team_share, Event, LeaseAsk, Load, PageEvent, State, TeamShareCheck};
use keepdeck_lifecycle::domain::model::{ExitReport, Intent, Place, Reply, Site};
use keepdeck_lifecycle::domain::world::{DeckFacts, ProjectFolder, TeamAtFacts, TeamFacts};
use keepdeck_lifecycle::infrastructure::requester::reply;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use tauri::ipc::Channel;
use tokio::sync::watch;

/// How many places the hint asks the disk about before it gives up.
const SUGGEST_TRIES: u32 = 100;

fn state_now(lifecycle: &Lifecycle) -> State {
    // Copied out, the borrow let go at once: the machine publishes under it.
    lifecycle.requester().machine().state().borrow().value.clone()
}

/// The snapshot now, then each change, on this channel — the one channel TS
/// hears the machine on — and that the machine stopped, if it does.
#[tauri::command]
pub async fn lifecycle_subscribe(lifecycle: tauri::State<'_, Lifecycle>, on_heard: Channel<Heard>) -> Result<(), String> {
    let states = lifecycle.requester().machine().state();
    tauri::async_runtime::spawn(publish(states, super::CARRIED, move |heard| on_heard.send(heard).is_ok()));
    Ok(())
}

/// Each state of the machine as a snapshot, while `send` is heard: its due
/// commands but those of the owners the app carries itself (`carried`).
/// When the machine's stream ends, the page is told it stopped: the app has
/// one machine, and nothing starts another.
pub(super) async fn publish(mut states: watch::Receiver<At<State>>, carried: &[Owner], mut send: impl FnMut(Heard) -> bool) {
    loop {
        let heard = {
            let at = states.borrow_and_update();
            let mut shown = snapshot(&at.value);
            shown.commands.retain(|due| !carried.contains(&due.owner));
            Heard::Snapshot { versioned: Box::new(Versioned { version: at.version, snapshot: shown }) }
        };
        if !send(heard) {
            return;
        }
        if states.changed().await.is_err() {
            break;
        }
    }
    send(Heard::Stopped);
}

#[tauri::command]
pub async fn lifecycle_boot_handshake(
    lifecycle: tauri::State<'_, Lifecycle>,
    page: u64,
    file: tauri::State<'_, crate::state::DeckFile>,
    mut deck: DeckFacts,
    load: Load,
    starts: Option<StartFacts>,
    mut bindings: Option<Box<keepdeck_lifecycle::domain::machine::migration::BindingFacts>>,
) -> Result<Reply, String> {
    // Read anew at each handshake, once for each directory. What the page
    // says of a repository is never taken.
    let mut seen = BTreeMap::new();
    let mut repo_at = |dir: &Dir| seen.entry(dir.clone()).or_insert_with(|| repo_of(dir)).clone();
    for workspace in &mut deck.workspaces {
        for folder in &mut workspace.folders {
            folder.common = repo_at(&folder.path);
        }
        for team in &mut workspace.teams {
            team.common = match &team.at {
                TeamAtFacts::Attached { cwd, .. } => repo_at(cwd),
                TeamAtFacts::Provisioning { .. } => None,
            };
        }
    }
    if let Some(bindings) = &mut bindings {
        bindings.registrations = deck.workspaces.iter().flat_map(|workspace| &workspace.teams)
            .filter(|team| bindings.unverified.contains(&team.id))
            .filter_map(|team| Some((team.id.clone(), registration_at(team)?)))
            .collect();
    }
    let mut current = file.acquire(page).await?;
    if !state_now(&lifecycle).accepts_handshake(page, starts.as_ref()) {
        use keepdeck_lifecycle::domain::model::{Answer, Refusal};
        return Ok(Reply::Answered { answer: Answer::refused(Refusal::Busy) });
    }
    let home = crate::paths::keepdeck_home().ok_or("no home directory for app state")?;
    let document = current.document;
    let roster = current.memberships.open(&home, &deck, starts.as_ref(), load, document);
    // A migration answers the handshake only after the same page saves
    // its deck. Release the writer first. The machine rechecks the page.
    drop(current);
    let candidates = starts.iter().flat_map(|facts| facts.panes.values())
        .filter(|pane| pane.assignment_uuid.is_none()).map(|_| uuid::Uuid::new_v4().to_string()).collect();
    Ok(reply(lifecycle.requester().request(|ask| Event::Page {
        page, event: PageEvent::Handshake { ask, deck, load, starts, candidates, bindings, roster: Some(roster) },
    }).await))
}

#[tauri::command]
pub async fn lifecycle_intent(lifecycle: tauri::State<'_, Lifecycle>, intent: Intent) -> Result<Reply, String> {
    let placement = intent.placement();
    let candidates: Vec<_> = (0..intent.assignment_count()).map(|_| uuid::Uuid::new_v4().to_string()).collect();
    // A spare for each: the machine passes over a number that has named a pane.
    let numbers = (0..2 * candidates.len()).map(|_| pane_number()).collect();
    let resolved = placement.as_ref().and_then(|path| crate::worktree::resolved(path).ok());
    Ok(reply(lifecycle.requester().request(|ask| {
        if candidates.is_empty() && resolved.is_none() { Event::Intent { ask, intent } }
        else { Event::Assigning { ask, intent, candidates, numbers, resolved } }
    }).await))
}

/// Twelve random digits, the first no zero, for a new pane. Drawn apart from
/// its seat's UUID, which is private and must not be told from it.
fn pane_number() -> u64 {
    const FIRST: u128 = 100_000_000_000;
    (FIRST + uuid::Uuid::new_v4().as_u128() % (9 * FIRST)) as u64
}

/// The repository a project folder is a checkout of — its common git
/// dir, one for all of its checkouts: what its branch names are unique
/// within. The page does not know it; the host tells the machine. None
/// outside git.
fn repo_of(cwd: &Dir) -> Option<Dir> {
    let repo = crate::worktree_arm::ExcludeRepo::of(std::path::Path::new(cwd.as_str())).ok()??;
    Some(Dir::new(&repo.common_dir().to_string_lossy()))
}

/// The linked checkout a team has in its directory now.
fn registration_at(team: &TeamFacts) -> Option<LinkedKey> {
    let TeamAtFacts::Attached { cwd, .. } = &team.at else { return None };
    let root = std::fs::canonicalize(cwd.as_str()).ok()?;
    crate::worktree::registered(std::path::Path::new(team.common.as_ref()?.as_str()), &root)
}

#[tauri::command]
pub async fn lifecycle_lease(lifecycle: tauri::State<'_, Lifecycle>, lease: LeaseAsk) -> Result<Reply, String> {
    Ok(reply(lifecycle.requester().request(|ask| Event::Lease { ask, lease }).await))
}

/// The page's facts of its panes, a whole newer set: the machine takes it,
/// and says which set it took in its snapshot.
#[tauri::command]
pub fn lifecycle_start_facts(lifecycle: tauri::State<'_, Lifecycle>, page: u64, facts: StartFacts) {
    lifecycle.requester().send(Event::Page { page, event: PageEvent::StartFacts { facts } });
}

/// A pane's process ended, as the page saw it: what the machine makes of
/// it, answered in the same step.
#[tauri::command]
pub async fn lifecycle_exit_observed(lifecycle: tauri::State<'_, Lifecycle>, report: ExitReport) -> Result<Reply, String> {
    Ok(reply(lifecycle.requester().request(|ask| Event::ExitObserved { ask, report }).await))
}

#[tauri::command]
pub fn lifecycle_release(lifecycle: tauri::State<'_, Lifecycle>, permit: PermitId) {
    lifecycle.requester().send(Event::Release { permit });
}

#[tauri::command]
pub fn lifecycle_applied(lifecycle: tauri::State<'_, Lifecycle>, page: u64, id: CommandId, outcome: Outcome) {
    lifecycle.requester().send(Event::Page { page, event: PageEvent::Answered { id, outcome } });
}

#[tauri::command]
pub fn lifecycle_hook_ended(lifecycle: tauri::State<'_, Lifecycle>, op: OpId) {
    lifecycle.requester().send(Event::HookEnded { op });
}

#[tauri::command]
pub fn lifecycle_deck_saved(lifecycle: tauri::State<'_, Lifecycle>, page: u64, revision: Revision) {
    lifecycle.requester().send(Event::Page { page, event: PageEvent::SameDeck { revision } });
}

/// What a close would end and may delete — the machine's rule first, then
/// git's word on the folders, verified against each receipt. `(async)`: it asks
/// git, off the main thread.
#[tauri::command(async)]
pub fn lifecycle_preview(lifecycle: tauri::State<'_, Lifecycle>, intent: Intent) -> Preview {
    let state = state_now(&lifecycle);
    let mut preview = queries::preview(&state, &intent);
    let doors = lifecycle.doors();
    let disband = preview.last_of.iter_mut().flat_map(|(_, disband)| &mut disband.folders);
    for folder in preview.folders.iter_mut().chain(disband) {
        folder.stays = queries::preview_owner(&state, folder)
            .is_none_or(|(ticket, protected)| doors.verify_created(ticket, &protected).is_err());
    }
    preview
}

#[tauri::command]
pub fn lifecycle_resume_offers(
    lifecycle: tauri::State<'_, Lifecycle>, workspace: WorkspaceId, team: TeamId, rows: Vec<ResumeCandidate>,
) -> Vec<Option<ResumeIssue>> {
    state_now(&lifecycle).resume_offers(&workspace, &team, &rows)
}

#[tauri::command]
pub fn lifecycle_claims(lifecycle: tauri::State<'_, Lifecycle>, path: Dir) -> Vec<Claim> {
    queries::claims(&state_now(&lifecycle), &path)
}

#[tauri::command(async)]
pub fn lifecycle_folder_usage(lifecycle: tauri::State<'_, Lifecycle>, read: FolderUsageRead) -> FolderUsage {
    super::folder_usage::read_usage(&lifecycle, &read)
}

#[tauri::command(async)]
pub fn lifecycle_preview_folder_change(
    lifecycle: tauri::State<'_, Lifecycle>, read: FolderUsageRead, from: ProjectFolder, path: String,
) -> queries::FolderChange {
    super::folder_usage::preview_change(&lifecycle, &read, from, path)
}

#[tauri::command(async)]
pub fn lifecycle_preview_team_target(
    lifecycle: tauri::State<'_, Lifecycle>,
    read: FolderUsageRead,
    team: Option<TeamId>,
    target: queries::ExistingTeamTarget,
) -> queries::TeamTargetPreview {
    super::folder_usage::preview_target(&lifecycle, &read, team, target)
}

#[tauri::command(async)]
pub fn lifecycle_mcp_worktrees(
    lifecycle: tauri::State<'_, Lifecycle>, read: FolderUsageRead, folders: Vec<ProjectFolder>,
) -> Option<Vec<Dir>> {
    let states = lifecycle.requester().machine().state();
    let checks = read.mcp_worktree_checks(&states.borrow().value, &folders)?;
    let doors = lifecycle.doors();
    let disks: Vec<_> = checks.iter().map(|check| doors.inspect_project(check)).collect();
    let current = states.borrow().clone();
    states.has_changed().ok()?;
    read.mcp_worktrees(&current.value, &folders, &disks)
}

#[tauri::command(async)]
pub fn lifecycle_preview_mcp_team(
    lifecycle: tauri::State<'_, Lifecycle>,
    read: FolderUsageRead,
    folders: Vec<ProjectFolder>,
    directory: Option<String>,
) -> queries::McpTeamSite {
    super::folder_usage::preview_mcp_team(&lifecycle, &read, &folders, directory.as_deref())
}

#[tauri::command]
pub fn lifecycle_check_team_share(site: Site, shared: bool, confirmation: Option<String>) -> TeamShareCheck {
    check_team_share(site, shared, confirmation.as_deref(), |snapshot| {
        format!("v1-{:x}", Sha256::digest(snapshot))
    })
}

#[tauri::command]
pub async fn lifecycle_begin_detach(lifecycle: tauri::State<'_, Lifecycle>, id: CommandId, read: FolderUsageRead) -> Result<Reply, String> {
    if let Some(disk) = super::folder_usage::inspect_target(&lifecycle, id, &read) {
        return Ok(reply(lifecycle.requester().request(|ask| Event::BeginTeam {
            ask, id, read: Box::new(read), disk: Box::new(disk),
        }).await));
    }
    if let Some(disk) = super::folder_usage::inspect_change(&lifecycle, id, &read) {
        return Ok(reply(lifecycle.requester().request(|ask| Event::BeginChange {
            ask, id, read: Box::new(read), disk: Box::new(disk),
        }).await));
    }
    let usage = super::folder_usage::read_usage(&lifecycle, &read);
    Ok(reply(lifecycle.requester().request(|ask| Event::BeginDetach {
        ask, id, read: Box::new(read), usage,
    }).await))
}

/// The place hint for a folder's new worktree, or the verdict on a place
/// typed by hand — the machine's rule first, then the disk's word. Without
/// a folder there is no repository to speak for. A team asking for its own
/// next worktree also gets the target it would leave.
#[tauri::command(async)]
pub fn lifecycle_location(
    lifecycle: tauri::State<'_, Lifecycle>,
    workspace: WorkspaceId,
    candidate: Option<Place>,
    folder_id: Option<String>,
    team: Option<TeamId>,
) -> Location {
    let state = state_now(&lifecycle);
    let previous = team.and_then(|team| queries::previous_target(&state, &workspace, &team).ok());
    let doors = lifecycle.doors();
    let Some(folder) = folder_id.and_then(|id| state.world.workspaces.get(&workspace)?.folder(&id)) else {
        return Location { place: candidate, held: None, source: None, previous };
    };
    let probe = |place: &Place| doors.probe(&folder.path, &place.path, &place.branch, None)
        .map(|plan| queries::tree_source(&state, &workspace, folder, &plan));
    if let Some(place) = candidate {
        let (held, source) = match queries::check(&state, &workspace, &folder.id, &place) {
            Some(held) => (Some(held), None),
            None => probe(&place).map_or((Some(PlaceHeld::Disk), None), |source| (None, source)),
        };
        return Location { place: Some(place), held, source, previous };
    }
    let mut from = 1;
    for _ in 0..SUGGEST_TRIES {
        let Some((n, place)) = queries::suggest(&state, &workspace, &folder.id, from) else { break };
        match probe(&place) {
            Ok(source) => return Location { place: Some(place), held: None, source, previous },
            Err(keepdeck_lifecycle::domain::doors::ProbeFailure::Unavailable) => break,
            Err(keepdeck_lifecycle::domain::doors::ProbeFailure::Taken) => from = n.saturating_add(1),
        }
    }
    Location { place: None, held: None, source: None, previous }
}
