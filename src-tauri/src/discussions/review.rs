//! Resolve one request from the main page against a pinned Plugin API v2 checkout.
pub(crate) mod recorded;

use super::*;
use keepdeck_discussions_api::Resource;
use keepdeck_git_operations::{
    domain::wire::GitFailure,
    infrastructure::{
        review::{Action, Answer},
        GitOperations,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Recipient {
    pane: String,
    assignment_uuid: String,
}

#[derive(Serialize)]
pub(crate) struct Response {
    #[serde(flatten)]
    answer: Answer,
    recipients: Vec<Recipient>,
}

pub(super) type Membership = HashMap<String, (PaneId, u64)>;

// The picker and the authority use the same live checkout membership.
pub(super) fn candidates<'a>(
    scope: &'a ReviewAccess,
    state: &'a State,
) -> impl Iterator<Item = (PaneId, &'a str, u64)> + 'a {
    let candidates: Vec<_> = state
        .starts
        .facts
        .iter()
        .flat_map(|facts| &facts.panes)
        .filter_map(|(&pane, fact)| {
            Some((
                pane,
                candidate_generation(scope, state, pane)?,
                fact.assignment_uuid.as_deref()?,
            ))
        })
        .collect();
    let holders = assignment_holders(state, candidates.iter().map(|&(_, _, uuid)| uuid));
    candidates
        .into_iter()
        .filter_map(move |(pane, generation, uuid)| {
            (holders.get(uuid) == Some(&Some(pane))).then_some((pane, uuid, generation))
        })
}

/// Find the requested identities in one pass over the deck. A missing identity,
/// or one that two panes record, even invalidly, has no holder.
pub(super) fn assignment_holders<'a>(
    state: &State,
    identities: impl IntoIterator<Item = &'a str>,
) -> HashMap<&'a str, Option<PaneId>> {
    let mut requested: HashMap<_, _> = identities.into_iter().map(|id| (id, None)).collect();
    if requested.is_empty() {
        return requested;
    }
    let mut repeated = HashSet::new();
    for (&pane, fact) in state.starts.facts.iter().flat_map(|facts| &facts.panes) {
        let Some(uuid) = fact.assignment_uuid.as_deref() else {
            continue;
        };
        let Some(holder) = requested.get_mut(uuid) else {
            continue;
        };
        if holder.replace(pane).is_some() {
            repeated.insert(uuid);
        }
    }
    for (&uuid, holder) in &mut requested {
        if repeated.contains(uuid)
            || holder.is_some_and(|pane| state.assignment_identity(pane) != Some(uuid))
        {
            *holder = None;
        }
    }
    requested
}

fn candidate_generation(scope: &ReviewAccess, state: &State, pane: PaneId) -> Option<u64> {
    let target = scope.target();
    let seat = state.starts.facts.as_ref()?.panes.get(&pane)?;
    let root = state.live_roots().0.get(&target.workspace)?;
    if seat.workspace != target.workspace
        || seat.instance != target.instance
        || state
            .forgotten
            .source(&target.workspace, Some(&seat.team), Some(&pane))
    {
        return None;
    }
    let directory = root.teams.get(&seat.team)?;
    let selected = match &target.team {
        Some(team) => team.id == seat.team,
        None => directory.cwd == root.directory.cwd,
    };
    selected.then_some(directory.generation)
}

pub(super) fn membership(
    scope: &ReviewAccess,
    state: &State,
    recipients: &[Author],
    allow_missing: bool,
) -> Option<Membership> {
    let requested = recipients.iter().filter_map(recipient_uuid);
    let mut members = HashMap::new();
    for (id, pane) in assignment_holders(state, requested) {
        let member = pane.and_then(|pane| Some((pane, candidate_generation(scope, state, pane)?)));
        if let Some(member) = member {
            members.insert(id.to_owned(), member);
        } else if !allow_missing {
            return None;
        }
    }
    Some(members)
}

pub(super) fn recipient_uuid(author: &Author) -> Option<&str> {
    match author {
        Author::Agent { assignment_uuid } => Some(assignment_uuid.as_str()),
        Author::User => None,
    }
}

fn recipients(scope: &ReviewAccess, state: &State) -> Vec<Recipient> {
    candidates(scope, state)
        .map(|(pane, uuid, _)| Recipient {
            pane: pane.to_string(),
            assignment_uuid: uuid.to_owned(),
        })
        .collect()
}
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Query {
    selection: Option<Selection>,
    snapshot: Option<String>,
    action: Action,
}

pub(super) fn stored_target(scope: &ReviewAccess, checkout: &Checkout) -> Result<Target, Failure> {
    Ok(Target {
        resource: Resource {
            workspace: scope.target().workspace.0.clone(),
            instance: scope.target().instance.clone(),
            source: identify(checkout).map_err(|_| Failure::Unavailable)?,
        },
        presentation: Presentation::Unavailable,
    })
}

pub(super) fn run(
    service: &Discussions,
    scope: ReviewAccess,
    page: u64,
    query: Query,
    deadline: Instant,
) -> Result<Answer, Failure> {
    if query.selection.is_some() && query.action.is_notification() {
        return Err(Failure::Invalid);
    }
    let checkout = scope.checkout().ok_or(Failure::Denied)?;
    let Some(selection) = query.selection else {
        if query.snapshot.is_some() {
            return Err(Failure::Invalid);
        }
        let request = query.action.for_checkout()?;
        let target = stored_target(&scope, &checkout)?;
        let caller = Caller::User {
            page,
            scope: Some(Box::new(scope)),
        };
        let (ticket, _held) = service.approve(caller, target, request, deadline)?;
        let mut out = Err(Failure::Unavailable);
        service.execute_stored(ticket, checkout, None, |reply| out = reply)?;
        return Answer::for_checkout(out?);
    };
    let file = scope
        .open(&checkout, &selection, &AtomicBool::new(false))
        .map_err(|why| match why {
            GitFailure::Revoked => Failure::Denied,
            GitFailure::Stale | GitFailure::Changed => Failure::Conflict,
            _ => Failure::Unavailable,
        })?;
    let file = Rc::new(file);
    let target = Target {
        resource: Resource {
            workspace: scope.target().workspace.0.clone(),
            instance: scope.target().instance.clone(),
            source: file.source().clone(),
        },
        presentation: file.presentation(),
    };
    let request = file.request(query.snapshot.as_deref(), query.action.prepare())?;
    let caller = Caller::User {
        page,
        scope: Some(Box::new(scope)),
    };
    let (ticket, _held) = service.approve(caller, target, request, deadline)?;
    let mut out = Err(Failure::Unavailable);
    service.execute_git(ticket, checkout, selection, Some(file.clone()), |reply| out = reply)?;
    // Locate quotations outside the Store transaction and lifecycle guard.
    file.answer(out?, &Author::User)
}

#[tauri::command]
pub(crate) async fn review_git<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    git: tauri::State<'_, GitOperations>,
    service: tauri::State<'_, Discussions>,
    owner: String,
    key: String,
    query: Query,
) -> Result<Response, Failure> {
    if webview.label() != crate::window_frame::MAIN {
        return Err(Failure::Denied);
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let page = service.access.lifecycle.borrow().value.page;
    let scope = git
        .review_access(owner.clone(), key.clone())
        .await
        .map_err(|_| Failure::Denied)?;
    let include_candidates = query.action.needs_recipients(query.selection.is_some());
    let db = service.inner().clone();
    let result =
        tauri::async_runtime::spawn_blocking(move || run(&db, scope, page, query, deadline))
            .await
            .map_err(|_| Failure::Unavailable)?;
    on_page(
        &git,
        &service,
        owner,
        key,
        page,
        deadline,
        |scope, state| {
            Ok(Response {
                answer: result?,
                recipients: if include_candidates {
                    recipients(scope, state)
                } else {
                    Vec::new()
                },
            })
        },
    )
    .await
}

/// A worker's pinned transaction does not pin the page receiving its answer.
/// Recheck the selection once the last await is over, including for notices
/// read without an open diff. Keep the guards only while projecting the reply.
pub(super) async fn on_page<T>(
    git: &GitOperations,
    service: &Discussions,
    owner: String,
    key: String,
    page: u64,
    deadline: Instant,
    reply: impl FnOnce(&ReviewAccess, &State) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let scope = git
        .review_access(owner, key)
        .await
        .map_err(|_| Failure::Denied)?;
    let state = service.access.lifecycle.borrow();
    let _held = scope
        .hold(state.value.live_roots())
        .ok_or(Failure::Denied)?;
    if state.value.page != page || Instant::now() >= deadline {
        return Err(Failure::Denied);
    }
    reply(&scope, &state.value)
}
