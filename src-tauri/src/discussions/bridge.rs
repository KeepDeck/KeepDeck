//! The main page can collect its own notices for the existing Git selection.
//! No path, workspace, author, session or permission comes from this wire.
use super::*;
use keepdeck_discussions_api::{DeliveryStatus, Resource, ReviewLink};
use keepdeck_git_operations::infrastructure::GitOperations;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Action {
    Inbox,
    Receipt {
        id: String,
        publication: String,
        accepted: bool,
    },
    Open {
        review: String,
        publication: String,
    },
}

#[derive(Serialize)]
pub(crate) struct Item {
    id: String,
    publication: String,
    review: String,
    number: u32,
}

#[derive(Serialize)]
pub(crate) struct Comment {
    body: String,
    quote: Option<String>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Answer {
    Inbox(Vec<Item>),
    Receipt,
    Open(Vec<Comment>),
}

pub(super) fn answer(reply: Reply) -> Result<Answer, ()> {
    match reply {
        Reply::Deliveries(rows) => Ok(Answer::Inbox(
            rows.into_iter()
                .filter(|row| row.status != DeliveryStatus::Delivered)
                .map(|row| Item {
                    id: row.notice.id,
                    publication: row.notice.link.publication_id,
                    review: row.notice.link.review_uid,
                    number: row.notice.number,
                })
                .collect(),
        )),
        Reply::Delivery(_) => Ok(Answer::Receipt),
        Reply::Linked { messages, .. } => Ok(Answer::Open(
            messages
                .into_iter()
                .map(|message| Comment {
                    body: message.revision.body,
                    quote: message.revision.anchor.map(|anchor| match anchor {
                        Anchor::GitV1(lines) => lines.excerpt.quote,
                        Anchor::ArtifactV1(excerpt) => excerpt.quote,
                    }),
                })
                .collect(),
        )),
        _ => Err(()),
    }
}

fn collect(
    service: &Discussions,
    scope: ReviewAccess,
    page: u64,
    action: Action,
    deadline: Instant,
) -> Result<Answer, ()> {
    let checkout = scope.checkout().ok_or(())?;
    let target = Target {
        resource: Resource {
            workspace: scope.target().workspace.0.clone(),
            instance: scope.target().instance.clone(),
            source: identify(&checkout).map_err(|_| ())?,
        },
        presentation: Presentation::Unavailable,
    };
    let mut receiver: Option<Receiver> = None;
    let request = match action {
        Action::Inbox => Request::Inbox,
        Action::Open {
            review,
            publication,
        } => Request::Open {
            link: ReviewLink {
                workspace: target.resource.workspace.clone(),
                review_uid: review,
                publication_id: publication,
            },
        },
        Action::Receipt {
            id,
            publication,
            accepted,
        } => {
            receiver = Some(Box::new(move |to, item| {
                if accepted
                    && matches!(to, Destination::InApp { page: p } if p == page)
                    && item.id == id
                {
                    Ack::Accepted {
                        notice_id: id.clone(),
                    }
                } else {
                    Ack::Refused
                }
            }));
            Request::Deliver {
                publication_id: publication,
            }
        }
    };
    let (ticket, _held) = service
        .approve(
            Caller::User {
                page,
                scope: Some(Box::new(scope)),
            },
            target,
            request,
            deadline,
        )
        .map_err(|_| ())?;
    let mut result = Err(());
    service
        .execute_notices(ticket, checkout, receiver, |reply| {
            result = reply.map_err(|_| ()).and_then(answer);
        })
        .map_err(|_| ())?;
    result
}

#[tauri::command]
pub(crate) async fn review_notices<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    git: tauri::State<'_, GitOperations>,
    service: tauri::State<'_, Discussions>,
    owner: String,
    key: String,
    action: Action,
) -> Result<Answer, ()> {
    if webview.label() != crate::window_frame::MAIN {
        return Err(());
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let page = service.access.lifecycle.borrow().value.page;
    let scope = git.review_access(owner, key).await.map_err(|_| ())?;
    let db = service.inner().clone();
    tauri::async_runtime::spawn_blocking(move || collect(&db, scope, page, action, deadline))
        .await
        .map_err(|_| ())?
}
