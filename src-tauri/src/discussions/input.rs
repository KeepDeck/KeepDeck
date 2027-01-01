//! Private editor recovery for the main page's authorized Git checkout.
use super::{review, Caller, Discussions, Reply, Request, ReviewAccess};
use keepdeck_discussions_api::{Failure, InputAnswer, InputRequest};
use keepdeck_git_operations::infrastructure::GitOperations;
use std::time::{Duration, Instant};

pub(super) fn run(
    service: &Discussions,
    scope: ReviewAccess,
    page: u64,
    action: InputRequest,
    deadline: Instant,
) -> Result<InputAnswer, Failure> {
    let checkout = scope.checkout().ok_or(Failure::Denied)?;
    let target = review::stored_target(&scope, &checkout)?;
    let caller = Caller::User {
        page,
        scope: Some(Box::new(scope)),
    };
    let (ticket, _held) = service.approve(caller, target, Request::Input(action), deadline)?;
    let mut result = Err(Failure::Unavailable);
    service.execute_stored(ticket, checkout, None, |reply| {
        result = reply.and_then(|reply| match reply {
            Reply::Input(answer) => Ok(answer),
            _ => Err(Failure::Unavailable),
        });
    })?;
    result
}

#[tauri::command]
pub(crate) async fn review_inputs<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    git: tauri::State<'_, GitOperations>,
    service: tauri::State<'_, Discussions>,
    owner: String,
    key: String,
    action: InputRequest,
) -> Result<InputAnswer, Failure> {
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
        tauri::async_runtime::spawn_blocking(move || run(&db, scope, page, action, deadline))
            .await
            .map_err(|_| Failure::Unavailable)?;
    review::on_page(&git, &service, owner, key, page, deadline, |_, _| result).await
}
