//! The app's system banners, sent so that a click on one is heard: the page
//! gives each an id, and a banner opened comes back to it by that id. What
//! the banner told of is the page's to know; how one is shown is
//! `keepdeck-banners`' own.
//!
//! macOS shows them only for an application: a dev build shows none, and so
//! does another system.

use tauri::{AppHandle, Runtime};
#[cfg(target_os = "macos")]
use tauri::{Emitter, Manager};

#[cfg(target_os = "macos")]
use crate::window_frame::MAIN;

/// The one event the page hears of a banner opened by, its id the payload —
/// the IPC contract with `src/ipc/notify.ts`.
#[cfg(target_os = "macos")]
const OPENED_EVENT: &str = "deck://banner-opened";

/// Show a banner, heard by `id` when it is opened, and whether the person was
/// told by it. `tag` names what it is about. Waits on a thread of its own:
/// macOS answers in its own time, and the first time the person does.
#[tauri::command]
pub async fn banner_show<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    title: String,
    body: Option<String>,
    tag: Option<String>,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        let banner = keepdeck_banners::domain::Banner { id, title, body, tag };
        let shown = tauri::async_runtime::spawn_blocking(move || {
            keepdeck_banners::infrastructure::show(&banner, move |id| opened(&app, id))
        });
        shown.await.unwrap_or_else(|error| {
            log::warn!("banners: a banner was not shown: {error}");
            false
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, id, title, body, tag);
        false
    }
}

/// The person opened the banner `id`: the window comes to them, and the page
/// hears which — also when the window did not come.
#[cfg(target_os = "macos")]
fn opened<R: Runtime>(app: &AppHandle<R>, id: String) {
    if let Some(window) = app.get_webview_window(MAIN) {
        // In this order: a window minimized or hidden takes no focus.
        for (step, done) in [("restore", window.unminimize()), ("show", window.show()), ("focus", window.set_focus())] {
            if let Err(error) = done {
                log::warn!("banners: could not {step} the window: {error}");
            }
        }
    }
    if let Err(error) = app.emit(OPENED_EVENT, id) {
        log::warn!("banners: could not tell the page of a banner opened: {error}");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::sync::mpsc;

    use tauri::Listener;

    use super::*;

    /// With no window to bring forward: the page hears of it all the same.
    #[test]
    fn a_banner_opened_is_told_to_the_page_by_its_id() {
        let app = tauri::test::mock_app();
        let (tell, heard) = mpsc::channel();
        app.listen_any("deck://banner-opened", move |event| {
            tell.send(event.payload().to_string()).expect("the test hears it");
        });
        opened(app.handle(), "b-1".into());
        assert_eq!(heard.try_recv().as_deref(), Ok("\"b-1\""));
    }
}
