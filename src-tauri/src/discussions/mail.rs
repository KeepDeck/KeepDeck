//! The resource owner registers one approved worktree for one live assignment.
//! A route id only selects a registration. Every read and receipt still needs
//! a fresh decision from that owner and a live, unchanged grant.
use super::bridge::{answer, Answer, Item};
use super::*;
use keepdeck_discussions_api::{DeliveryStatus, Resource};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

// The receiving mailbox retains at most 50 entries, including ordinary mail.
const RECENT_LINK_LIMIT: usize = 50;

#[derive(Clone, Default)]
pub(super) struct Registry(Arc<Mutex<HashMap<String, Arc<Route>>>>);

type Allowed = dyn Fn(&ResourceGrant, &Target, &Request) -> bool + Send + Sync;

struct Route {
    original: ResourceGrant,
    current: Current,
    identity: Identity,
    target: Target,
    checkout: Arc<Checkout>,
    allowed: Box<Allowed>,
    active: Arc<Activation>,
}

#[must_use]
pub struct Registration {
    registry: Registry,
    id: String,
    revoke: Revocation,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.registry
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
        // The revocation handle fences work already taken from the registry.
        (self.wake)();
    }
}

impl Discussions {
    /// Called by the Rust resource resolver on its blocking worker, outside
    /// the grant lock. Drop before changing a session, grant or checkout.
    /// No resolver installed means the durable deliveries stay in the store.
    pub fn register_mail(
        &self,
        original: ResourceGrant,
        current: Current,
        checkout: Checkout,
        allowed: impl Fn(&ResourceGrant, &Target, &Request) -> bool + Send + Sync + 'static,
    ) -> Result<Registration, Failure> {
        checkout.verify().map_err(|_| Failure::Denied)?;
        let target = Target {
            resource: Resource {
                workspace: original.workspace.clone(),
                instance: original.instance.clone(),
                source: identify(&checkout).map_err(|_| Failure::Denied)?,
            },
            presentation: Presentation::Unavailable,
        };
        let caller = Caller::Agent {
            original: original.clone(),
            current: current.clone(),
            conversation: None,
        };
        let identity = self.access.live(&caller, &target).ok_or(Failure::Denied)?.0;
        let registration = Registration {
            registry: self.mail.clone(),
            id: uuid::Uuid::new_v4().to_string(),
            revoke: Revocation(Arc::new(Activation::default())),
            wake: self.wake.clone(),
        };
        let route = Route {
            original,
            current,
            identity,
            target,
            checkout: Arc::new(checkout),
            allowed: Box::new(allowed),
            active: registration.revoke.0.clone(),
        };
        self.mail
            .0
            .lock()
            .map_err(|_| Failure::Unavailable)?
            .insert(registration.id.clone(), Arc::new(route));
        (self.wake)();
        Ok(registration)
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Action {
    Routes,
    Check {
        route: String,
    },
    Inbox {
        route: String,
    },
    Receipt {
        route: String,
        id: String,
        publication: String,
        accepted: bool,
    },
}

#[derive(Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub(crate) enum Response {
    Routes(Vec<String>),
    Delivered(Vec<String>),
    Inbox {
        pane: String,
        assignment_uuid: String,
        session: u64,
        workspace: String,
        instance: String,
        team: String,
        items: Vec<Item>,
        recent: Vec<Item>,
    },
    Receipt,
}

pub(super) fn collect(
    service: &Discussions,
    action: Action,
    deadline: Instant,
) -> Result<Response, ()> {
    let checking = matches!(&action, Action::Check { .. });
    let (key, request, receipt) = match action {
        Action::Routes => {
            return Ok(Response::Routes(
                service
                    .mail
                    .0
                    .lock()
                    .map_err(|_| ())?
                    .keys()
                    .cloned()
                    .collect(),
            ));
        }
        Action::Check { route } | Action::Inbox { route } => (route, Request::Inbox, None),
        Action::Receipt {
            route,
            id,
            publication,
            accepted,
        } => (
            route,
            Request::Deliver {
                publication_id: publication,
                notice_id: id,
            },
            Some(accepted),
        ),
    };
    let route = service
        .mail
        .0
        .lock()
        .map_err(|_| ())?
        .get(&key)
        .cloned()
        .ok_or(())?;
    let grant = &route.original;
    if !(route.allowed)(grant, &route.target, &request) {
        return Err(());
    }
    let (mut ticket, _held) = service
        .agent(
            grant.clone(),
            route.current.clone(),
            route.target.clone(),
            request,
            deadline,
        )
        .map_err(|_| ())?;
    if ticket.identity != route.identity {
        return Err(());
    }
    let Subject::Agent { assignment_uuid } = &ticket.identity.subject else {
        return Err(());
    };
    let uuid = assignment_uuid.clone();
    ticket.active = route.active.clone();
    let receiver = receipt.map(|accepted| {
        let expected = uuid.clone();
        let pane_id = grant.pane.clone();
        let session_id = grant.session;
        Box::new(move |to: Destination, item: &Notice| {
            if accepted
                && matches!(to, Destination::Mail { pane, session, assignment_uuid }
                if pane == pane_id && session == session_id && assignment_uuid == expected)
            {
                Ack::Accepted {
                    notice_id: item.id.clone(),
                }
            } else {
                Ack::Refused
            }
        }) as Receiver
    });
    let mut result = Err(());
    service
        .execute_notices(ticket, route.checkout.clone(), receiver, |reply| {
            if checking {
                if let Ok(Reply::Deliveries(rows)) = reply {
                    result = Ok(Response::Delivered(
                        rows.into_iter()
                            .filter(|row| row.status == DeliveryStatus::Delivered)
                            .map(|row| row.notice.id)
                            .collect(),
                    ));
                }
                return;
            }
            // A new grant may have no pending deliveries. Rebuild only the
            // bounded link history for that recipient, newest first. Check
            // still verifies each link before it can leave the inbox.
            let recent = match &reply {
                Ok(Reply::Deliveries(rows)) => rows
                    .iter()
                    .rev()
                    .filter(|row| row.status == DeliveryStatus::Delivered)
                    .take(RECENT_LINK_LIMIT)
                    .map(|row| Item::from(row.notice.clone()))
                    .collect(),
                _ => Vec::new(),
            };
            result = match reply.map_err(|_| ()).and_then(answer) {
                Ok(Answer::Inbox(items)) => Ok(Response::Inbox {
                    pane: grant.pane.clone(),
                    session: grant.session,
                    assignment_uuid: uuid,
                    workspace: grant.workspace.clone(),
                    instance: grant.instance.clone(),
                    team: grant.team.clone(),
                    items,
                    recent,
                }),
                Ok(Answer::Receipt) => Ok(Response::Receipt),
                _ => Err(()),
            };
        })
        .map_err(|_| ())?;
    result
}

#[tauri::command]
pub(crate) async fn review_mail<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    service: tauri::State<'_, Discussions>,
    action: Action,
) -> Result<Response, ()> {
    if webview.label() != crate::window_frame::MAIN {
        return Err(());
    }
    let db = service.inner().clone();
    let deadline = Instant::now() + Duration::from_secs(15);
    tauri::async_runtime::spawn_blocking(move || collect(&db, action, deadline))
        .await
        .map_err(|_| ())?
}
