//! The main page owns the dock's DOM. WebKit supplies its blank browsing
//! context and Tauri owns the native window. Its unique label identifies
//! this opening even if a close request or notification arrives late.

use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

use crate::window_frame::MAIN;

const PREFIX: &str = "dock-";
const CLOSED: &str = "dock-window-closed";

pub(crate) fn current<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.webview_windows()
        .into_values()
        .find(|window| window.label().starts_with(PREFIX))
}

/// WebKit asks synchronously on the main thread. The window is registered
/// with Tauri before this returns, so the next request sees it.
#[cfg(target_os = "macos")]
pub fn open<R: Runtime>(
    app: &AppHandle<R>,
    url: tauri::Url,
    features: tauri::webview::NewWindowFeatures,
) -> tauri::webview::NewWindowResponse<R> {
    use objc2::MainThreadMarker;
    use objc2_web_kit::WKUserContentController;
    use tauri::{webview::NewWindowResponse, WebviewUrl, WebviewWindowBuilder};

    const BLANK: &str = "about:blank";
    if url.as_str() != BLANK || current(app).is_some() {
        return NewWindowResponse::Deny;
    }
    let Some(main) = MainThreadMarker::new() else {
        return NewWindowResponse::Deny;
    };

    // WebKit requires this exact configuration. Its user content controller
    // can be shared with the opener. Wry installs an "ipc" handler there and
    // removes it on drop, so sharing could break the main page on close.
    // SAFETY: this is WebKit's main-thread callback, before the new view
    // has been constructed. The configuration retains the new controller.
    let content = unsafe {
        let content = WKUserContentController::new(main);
        features
            .opener()
            .target_configuration
            .setUserContentController(&content);
        content
    };

    let label = format!("{PREFIX}{}", uuid::Uuid::new_v4());
    let built = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .window_features(features)
        .title("KeepDeck")
        .resizable(true)
        .disable_drag_drop_handler()
        .on_navigation(|url| url.as_str() == BLANK)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build();
    match built {
        Ok(window) => {
            // Wry skips loading about:blank. Only the opener supplies the
            // document, and all IPC remains on the opener.
            // SAFETY: still on the main thread, before returning the new
            // view to WebKit. Only this child uses the controller.
            unsafe {
                content.removeAllUserScripts();
                content.removeAllScriptMessageHandlers();
            }
            NewWindowResponse::Create { window }
        }
        Err(error) => {
            log::warn!("dock window: {error}");
            NewWindowResponse::Deny
        }
    }
}

#[tauri::command]
pub fn dock_window_id<R: Runtime>(window: WebviewWindow<R>) -> Option<String> {
    if window.label() != MAIN {
        return None;
    }
    current(window.app_handle()).map(|child| child.label().to_owned())
}

#[tauri::command]
pub fn close_dock_window<R: Runtime>(window: WebviewWindow<R>, id: String) -> tauri::Result<()> {
    if window.label() == MAIN && id.starts_with(PREFIX) {
        if let Some(child) = window.get_webview_window(&id) {
            return child.destroy();
        }
    }
    Ok(())
}

/// Files and Git open their resident preview in the main document. Only
/// transfer focus between this pair, and never pull another app forward.
#[tauri::command]
pub fn focus_dock_preview<R: Runtime>(
    window: WebviewWindow<R>,
    id: String,
    show: bool,
) -> tauri::Result<bool> {
    if window.label() != MAIN || !id.starts_with(PREFIX) {
        return Ok(false);
    }
    let Some(child) = window.get_webview_window(&id) else {
        return Ok(false);
    };
    let (from, to) = if show { (child, window) } else { (window, child) };
    if !from.is_focused()? || (!show && to.is_minimized()?) {
        return Ok(false);
    }
    if to.is_minimized()? {
        to.unminimize()?;
    }
    to.set_focus()?;
    Ok(true)
}

/// Either the owner is gone or this particular child lost its WebKit process.
pub fn page_gone<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if let Some(window) = current(app).filter(|child| label == MAIN || label == child.label()) {
        if let Err(error) = window.destroy() {
            log::warn!("dock window: {error}");
        }
    }
}

/// A close request may still be cancelled. Notify the opener once Tauri
/// has removed the window, including when the person used the close button.
pub fn destroyed<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if label == MAIN {
        page_gone(app, MAIN);
    } else if label.starts_with(PREFIX) {
        if let Err(error) = app.emit_to(MAIN, CLOSED, label) {
            log::warn!("dock window closed: {error}");
        }
    }
}
