//! The app's system banners, sent so that a click on one is heard: the page
//! gives each an id, and a banner opened comes back to it by that id. What
//! the banner told of is the page's to know; how one is shown is
//! `keepdeck-banners`' own.
//!
//! macOS shows them only for an application: a dev build shows none, and so
//! does another system.

use keepdeck_banners::domain::Permission;
#[cfg(target_os = "macos")]
use keepdeck_banners::infrastructure::{self as center, OnOpen};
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
/// told by it. `tag` names what it is about.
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
        of_macos(app, false, move |on_open| center::show(&banner, on_open)).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, id, title, body, tag);
        false
    }
}

/// What macOS allows, for the settings page. The person is asked nothing.
#[tauri::command]
pub async fn banner_permission<R: Runtime>(app: AppHandle<R>) -> Permission {
    #[cfg(target_os = "macos")]
    {
        of_macos(app, Permission::Unavailable, center::permission).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Permission::Unavailable
    }
}

/// Have macOS ask the person, who pressed "Allow", and what it allows then.
#[tauri::command]
pub async fn banner_permission_ask<R: Runtime>(app: AppHandle<R>) -> Permission {
    #[cfg(target_os = "macos")]
    {
        of_macos(app, Permission::Unavailable, center::ask_permission).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Permission::Unavailable
    }
}

/// What `asks` hears, on a thread of its own: macOS answers in its own time,
/// and sometimes the person does; `failed` if it panicked. Every door goes
/// through here: whichever is first gives macOS who hears a banner opened,
/// for the life of the process.
#[cfg(target_os = "macos")]
async fn of_macos<R: Runtime, T: Send + 'static>(
    app: AppHandle<R>,
    failed: T,
    asks: impl FnOnce(OnOpen) -> T + Send + 'static,
) -> T {
    let asked = tauri::async_runtime::spawn_blocking(move || asks(Box::new(move |id| opened(&app, id))));
    asked.await.unwrap_or_else(|error| {
        log::warn!("banners: macOS was not asked: {error}");
        failed
    })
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

    /// Through what every door asks macOS by, and with no window to bring
    /// forward: the page hears of it all the same.
    #[test]
    fn a_banner_opened_is_told_to_the_page_by_its_id() {
        let app = tauri::test::mock_app();
        let (tell, heard) = mpsc::channel();
        app.listen_any("deck://banner-opened", move |event| {
            tell.send(event.payload().to_string()).expect("the test hears it");
        });
        let asked = of_macos(app.handle().clone(), "failed", |on_open| {
            on_open("b-1".into());
            "asked"
        });
        assert_eq!(tauri::async_runtime::block_on(asked), "asked");
        assert_eq!(heard.try_recv().as_deref(), Ok("\"b-1\""));
    }
}
