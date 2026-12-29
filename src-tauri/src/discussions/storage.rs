//! Profile aggregates only. The main page can adjust the two limits but
//! cannot name an author, read drafts or delete anything through this door.
use super::*;
use keepdeck_discussions_api::{StorageReport, StorageRequest};
use std::time::Duration;

fn collect(
    service: &Discussions,
    page: u64,
    deadline: Instant,
    request: StorageRequest,
) -> Result<StorageReport, Failure> {
    let grant = Grant::Storage {
        page,
        deadline,
        operation: Operation::Storage(request),
    };
    let mut result = Err(Failure::Unavailable);
    service.execute(grant, |answer| {
        result = answer.and_then(|reply| match reply {
            Reply::Storage(report) => Ok(report),
            _ => Err(Failure::Unavailable),
        });
    })?;
    result
}

#[tauri::command]
pub(crate) async fn discussion_storage<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    service: tauri::State<'_, Discussions>,
    request: StorageRequest,
) -> Result<StorageReport, Failure> {
    if webview.label() != crate::window_frame::MAIN {
        return Err(Failure::Denied);
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let page = service.access.lifecycle.borrow().value.page;
    let db = service.inner().clone();
    tauri::async_runtime::spawn_blocking(move || collect(&db, page, deadline, request))
        .await
        .map_err(|_| Failure::Unavailable)?
}
