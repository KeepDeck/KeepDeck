//! The main page owns the dock's DOM. WebKit supplies its blank browsing
//! context and Tauri owns the native window. Its unique label identifies
//! this opening even if a close request or notification arrives late.

use keepdeck_window::domain::dock::{Effect, Event};
use keepdeck_window::infrastructure::dock::DockWindow;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

use crate::window_frame::MAIN;

const PREFIX: &str = "dock-";
const CLOSED: &str = "dock-window-closed";
const READY: &str = "dock-window-ready";
const REFUSED: &str = "dock-window-refused";

#[cfg(any(target_os = "macos", test))]
fn label_from_url(url: &tauri::Url) -> Option<String> {
    let raw = url.as_str().strip_prefix("about:blank?kd=")?;
    let id = uuid::Uuid::parse_str(raw).ok()?;
    if id.get_version_num() != 4
        || id.get_variant() != uuid::Variant::RFC4122
        || raw != id.to_string()
    {
        return None;
    }
    Some(format!("{PREFIX}{id}"))
}

fn notify<R: Runtime>(app: &AppHandle<R>, event: &str, id: &str) {
    if let Err(error) = app.emit_to(MAIN, event, id) {
        log::warn!("dock window {event}: {error}");
    }
}

fn send<R: Runtime>(app: &AppHandle<R>, event: Event) -> Option<Effect> {
    let effect = app.state::<DockWindow>().send(event)?;
    match effect {
        Effect::Destroy(id) => {
            if let Some(child) = app.get_webview_window(&id) {
                if let Err(error) = child.destroy() {
                    log::warn!("dock window destroy: {error}");
                    let _ = send(app, Event::DestroyFailed(id));
                }
            } else {
                let _ = send(app, Event::Destroyed(id));
            }
        }
        Effect::Ready(id) => notify(app, READY, &id),
        Effect::Closed(id) => notify(app, CLOSED, &id),
        Effect::Refused(id) => notify(app, REFUSED, &id),
        Effect::ForwardMenu | Effect::Build => return Some(effect),
    }
    None
}

pub(crate) fn forward_menu<R: Runtime>(
    app: &AppHandle<R>,
    close: bool,
    is_focused: impl Fn(&WebviewWindow<R>) -> tauri::Result<bool>,
) -> bool {
    let focused = |label: &str| {
        app.get_webview_window(label)
            .is_some_and(|window| is_focused(&window).unwrap_or(false))
    };
    let main_focused = focused(MAIN);
    let child_focused = app.state::<DockWindow>().id().filter(|id| focused(id));
    send(
        app,
        Event::Menu {
            main_focused,
            child_focused,
            close,
        },
    ) == Some(Effect::ForwardMenu)
}

/// WebKit asks synchronously. Reserve the opening before building the view.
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
    let Some(label) = label_from_url(&url) else {
        return NewWindowResponse::Deny;
    };
    let Some(main) = MainThreadMarker::new() else {
        return NewWindowResponse::Deny;
    };
    if send(app, Event::Open(label.clone())) != Some(Effect::Build) {
        return NewWindowResponse::Deny;
    }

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

    // Wry skips its initial load only for the exact blank URL.
    let blank = tauri::Url::parse(BLANK).expect("static blank URL");
    let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(blank))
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
            let _ = send(app, Event::Built(label));
            NewWindowResponse::Create { window }
        }
        Err(error) => {
            let _ = send(app, Event::BuildFailed(label));
            log::warn!("dock window: {error}");
            NewWindowResponse::Deny
        }
    }
}

#[tauri::command]
pub fn close_dock_window<R: Runtime>(window: WebviewWindow<R>, id: String) {
    if window.label() == MAIN && id.starts_with(PREFIX) {
        let _ = send(window.app_handle(), Event::Close(id));
    }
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
    let (from, to) = if show {
        (child, window)
    } else {
        (window, child)
    };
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
    if label == MAIN {
        let _ = send(app, Event::OwnerGone);
    } else if label.starts_with(PREFIX) {
        let _ = send(app, Event::Close(label.to_owned()));
    }
}

/// A close request may still be cancelled. Notify the opener once Tauri
/// has removed the window, including when the person used the close button.
pub fn destroyed<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if label == MAIN {
        page_gone(app, MAIN);
    } else if label.starts_with(PREFIX) {
        let _ = send(app, Event::Destroyed(label.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_canonical_blank_request_with_one_random_uuid_can_open() {
        let id = "84817cb7-01e3-469e-9fd8-4bc83e108d88";
        let requested = |url: &str| label_from_url(&tauri::Url::parse(url).unwrap());
        let url = format!("about:blank?kd={id}");
        assert_eq!(requested(&url), Some(format!("dock-{id}")));
        for invalid in [
            "about:blank".to_owned(),
            format!("about:blank?kd={}", id.to_uppercase()),
            format!("about:blank?kd={}", id.replace('-', "")),
            "about:blank?kd=00000000-0000-0000-0000-000000000000".to_owned(),
            format!("{url}&kd={id}"),
            format!("{url}#extra"),
            format!("https://example.com/?kd={id}"),
        ] {
            assert_eq!(requested(&invalid), None, "{invalid}");
        }
    }
}
