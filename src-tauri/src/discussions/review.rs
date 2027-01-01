//! Resolve one request from the main page against a pinned Plugin API v2 checkout.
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

// The picker and the authority use the same live checkout membership.
pub(super) fn candidates<'a>(
    scope: &'a ReviewAccess,
    state: &'a State,
) -> impl Iterator<Item = (PaneId, &'a str, u64)> + 'a {
    let target = scope.target();
    let roots = state.live_roots();
    let root = roots.0.get(&target.workspace);
    state
        .starts
        .facts
        .iter()
        .flat_map(|facts| &facts.panes)
        .filter_map(move |(&pane, seat)| {
            let root = root?;
            if seat.workspace != target.workspace
                || seat.instance != target.instance
                || state
                    .forgotten
                    .source(&target.workspace, Some(&seat.team), Some(&pane))
            {
                return None;
            }
            let directory = root.teams.get(&seat.team)?;
            if !match &target.team {
                Some(team) => team.id == seat.team,
                None => directory.cwd == root.directory.cwd,
            } {
                return None;
            }
            Some((pane, state.assignment_uuid(pane)?, directory.generation))
        })
}

pub(super) fn membership(
    scope: &ReviewAccess,
    state: &State,
    recipients: &[Author],
) -> Option<Vec<(PaneId, u64)>> {
    let mut requested: std::collections::BTreeSet<_> = recipients
        .iter()
        .filter_map(|author| match author {
            Author::Agent { assignment_uuid } => Some(assignment_uuid.as_str()),
            Author::User => None,
        })
        .collect();
    let mut found = Vec::new();
    if !requested.is_empty() {
        for (pane, uuid, generation) in candidates(scope, state) {
            if requested.remove(uuid) {
                found.push((pane, generation));
                if requested.is_empty() {
                    break;
                }
            }
        }
    }
    requested.is_empty().then_some(found)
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
    service.execute_file(ticket, checkout, selection, Some(file.clone()), |reply| out = reply)?;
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
    let db = service.inner().clone();
    let result =
        tauri::async_runtime::spawn_blocking(move || run(&db, scope, page, query, deadline))
            .await
            .map_err(|_| Failure::Unavailable)?;
    on_page(&git, &service, owner, key, page, deadline, |scope, state| {
        Ok(Response {
            answer: result?,
            recipients: recipients(scope, state),
        })
    })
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
