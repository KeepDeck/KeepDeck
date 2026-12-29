//! The main page can collect its own notices for the existing Git selection.
//! No path, workspace, author, session or permission comes from this wire.
use super::*;
use crate::tasks::TasksState;
use keepdeck_discussions_api::{
    anchor::Side, DeliveryStatus, Notice, PublishedMessage, Resource, ReviewLink,
};
use keepdeck_git_operations::domain::wire::GitName;
use keepdeck_git_operations::infrastructure::GitOperations;
use keepdeck_tasks::infrastructure::board::doors::{PageAnswer, PageRead};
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
    Threads {
        review: String,
        publication: String,
    },
    LinkTask {
        review: String,
        publication: String,
        thread: String,
        task: String,
        uid: String,
        life: u64,
    },
    Thread {
        review: String,
        publication: String,
        thread: String,
        after: i64,
    },
}

#[derive(Serialize)]
pub(crate) struct Item {
    id: String,
    publication: String,
    review: String,
    number: u32,
}

impl From<Notice> for Item {
    fn from(notice: Notice) -> Self {
        Self {
            id: notice.id,
            publication: notice.link.publication_id,
            review: notice.link.review_uid,
            number: notice.number,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct Comment {
    body: String,
    quote: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Location {
    path: GitName,
    side: Side,
    lines: std::ops::Range<u32>,
}

#[derive(Serialize)]
pub(crate) struct Choice {
    thread: String,
    location: Option<Location>,
}

#[derive(Serialize)]
pub(crate) struct Post {
    id: String,
    body: String,
    round: u32,
}

fn post(message: PublishedMessage) -> Post {
    let draft = message.revision;
    Post {
        id: draft.message.message_id,
        body: draft.body,
        round: draft.round,
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Answer {
    Inbox(Vec<Item>),
    Receipt,
    Open(Vec<Comment>),
    Choices(Vec<Choice>),
    Thread {
        tasks: Vec<String>,
        root: Post,
        quote: Option<String>,
        replies: Vec<Post>,
        next: Option<i64>,
    },
}

pub(crate) fn answer(reply: Reply) -> Result<Answer, ()> {
    match reply {
        Reply::Deliveries(rows) => Ok(Answer::Inbox(
            rows.into_iter()
                .filter(|row| row.status != DeliveryStatus::Delivered)
                .map(|row| Item::from(row.notice))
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

// Only the in-app view gets identifiers for navigating to a thread.
// The mail response remains the original list of comments and quotations.
pub(super) fn page_answer(reply: Reply) -> Result<Answer, ()> {
    match reply {
        Reply::Linked { messages, .. } => {
            let mut seen = std::collections::BTreeSet::new();
            let mut choices = Vec::new();
            for message in messages {
                let thread = message.revision.thread_id;
                if !seen.insert(thread.clone()) {
                    continue;
                }
                let location = match message.revision.anchor {
                    Some(Anchor::GitV1(lines)) => {
                        let file = match lines.side {
                            Side::Before => lines.before,
                            Side::After => lines.after,
                        }
                        .ok_or(())?;
                        Some(Location {
                            path: file.path.into(),
                            side: lines.side,
                            lines: lines.lines,
                        })
                    }
                    None => None,
                    _ => return Err(()),
                };
                choices.push(Choice { thread, location });
            }
            Ok(Answer::Choices(choices))
        }
        Reply::TaskLinked => Ok(Answer::Receipt),
        Reply::NoticeThread {
            task_uids,
            mut root,
            replies,
            next,
        } => {
            let quote = match root.revision.anchor.take() {
                Some(Anchor::GitV1(lines)) => Some(lines.excerpt.quote),
                None => None,
                _ => return Err(()),
            };
            Ok(Answer::Thread {
                tasks: task_uids,
                root: post(*root),
                quote,
                replies: replies.into_iter().map(post).collect(),
                next,
            })
        }
        _ => answer(reply),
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
    let legacy_open = matches!(&action, Action::Open { .. });
    let request = match action {
        Action::Inbox => Request::Inbox,
        Action::Open {
            review,
            publication,
        }
        | Action::Threads {
            review,
            publication,
        } => Request::Open {
            link: ReviewLink {
                workspace: target.resource.workspace.clone(),
                review_uid: review,
                publication_id: publication,
            },
        },
        Action::LinkTask {
            review,
            publication,
            thread,
            uid,
            ..
        } => Request::LinkTask {
            link: ReviewLink {
                workspace: target.resource.workspace.clone(),
                review_uid: review,
                publication_id: publication,
            },
            thread_id: thread,
            task_uid: uid,
        },
        Action::Thread {
            review,
            publication,
            thread,
            after,
        } => Request::NoticeThread {
            link: ReviewLink {
                workspace: target.resource.workspace.clone(),
                review_uid: review,
                publication_id: publication,
            },
            thread_id: thread,
            after,
        },
        Action::Receipt {
            id,
            publication,
            accepted,
        } => {
            receiver = Some(Box::new(move |to, item| {
                if accepted && matches!(to, Destination::InApp { page: p } if p == page) {
                    Ack::Accepted {
                        notice_id: item.id.clone(),
                    }
                } else {
                    Ack::Refused
                }
            }));
            Request::Deliver {
                publication_id: publication,
                notice_id: id,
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
            result = reply
                .map_err(|_| ())
                .and_then(if legacy_open { answer } else { page_answer });
        })
        .map_err(|_| ())?;
    result
}

#[tauri::command]
pub(crate) async fn review_notices<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    git: tauri::State<'_, GitOperations>,
    service: tauri::State<'_, Discussions>,
    tasks: tauri::State<'_, TasksState>,
    owner: String,
    key: String,
    action: Action,
) -> Result<Answer, ()> {
    if webview.label() != crate::window_frame::MAIN {
        return Err(());
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let page = service.access.lifecycle.borrow().value.page;
    let reading = matches!(action, Action::Threads { .. } | Action::Thread { .. });
    let scope = git
        .review_access(owner.clone(), key.clone())
        .await
        .map_err(|_| ())?;
    // Resolve the visible key on this exact board. Never follow a recycled
    // key or let the caller supply a different workspace. No watch is held
    // during the board read. collect pins the checkout again at each gate.
    if let Action::LinkTask {
        task, uid, life, ..
    } = &action
    {
        let row = tasks
            .page_read(&scope.target().workspace.0, task, PageRead::Details)
            .await
            .map_err(|_| ())?;
        let PageAnswer::Details { task: details } = row.answer else {
            return Err(());
        };
        if row.life != *life || details.id != *task || details.uid != *uid {
            return Err(());
        }
    }
    let db = service.inner().clone();
    let result =
        tauri::async_runtime::spawn_blocking(move || collect(&db, scope, page, action, deadline))
            .await
            .map_err(|_| ())??;
    if reading {
        let scope = git.review_access(owner, key).await.map_err(|_| ())?;
        let state = service.access.lifecycle.borrow();
        let _held = scope.hold(state.value.live_roots()).ok_or(())?;
        if state.value.page != page || Instant::now() >= deadline {
            return Err(());
        }
    }
    Ok(result)
}
