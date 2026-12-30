//! Trusted page adapter. The caller supplies no roots or filesystem grant.
use crate::window_frame::MAIN;
use keepdeck_file_preview::{
    domain::{PreviewFailure, PreviewMode, PreviewOpen, PreviewRender, PreviewTarget},
    infrastructure::Previews,
};
use std::sync::Arc;
use tauri::{Runtime, State, Webview};

pub struct FilePreviews(Arc<Previews>);

impl FilePreviews {
    pub fn new(machine: keepdeck_lifecycle::infrastructure::requester::Requester) -> Self {
        let states = machine.machine().state();
        Self(Arc::new(Previews::new(
            crate::containment::is_unbounded_root,
            move || {
                if states.has_changed().is_err() {
                    return Default::default();
                }
                states.borrow().value.live_roots().clone()
            },
        )))
    }
}

fn main_page<R: Runtime>(webview: &Webview<R>) -> Result<(), PreviewFailure> {
    if webview.label() != MAIN {
        return Err(PreviewFailure::Denied);
    }
    Ok(())
}

#[tauri::command]
pub async fn project_preview_open<R: Runtime>(
    webview: Webview<R>,
    previews: State<'_, FilePreviews>,
    request_id: String,
    path: String,
    target: Option<PreviewTarget>,
) -> Result<PreviewOpen, PreviewFailure> {
    main_page(&webview)?;
    let request = previews
        .inner()
        .0
        .begin_for(request_id, path, target.as_ref())?;
    tauri::async_runtime::spawn_blocking(move || request.open())
        .await
        .map_err(|_| PreviewFailure::Unavailable)?
}

#[tauri::command]
pub async fn project_preview_render<R: Runtime>(
    webview: Webview<R>,
    previews: State<'_, FilePreviews>,
    request_id: String,
    path: String,
    target: Option<PreviewTarget>,
    version: String,
    mode: PreviewMode,
) -> Result<PreviewRender, PreviewFailure> {
    main_page(&webview)?;
    let request = previews
        .inner()
        .0
        .begin_for(request_id, path, target.as_ref())?;
    tauri::async_runtime::spawn_blocking(move || request.render(&version, mode))
        .await
        .map_err(|_| PreviewFailure::Unavailable)?
}

#[tauri::command]
pub fn project_preview_cancel<R: Runtime>(
    webview: Webview<R>,
    previews: State<'_, FilePreviews>,
    request_id: String,
) -> Result<(), PreviewFailure> {
    main_page(&webview)?;
    previews.inner().0.cancel(&request_id);
    Ok(())
}
