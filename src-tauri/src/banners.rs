//! The app's system banners, sent so that a click on one is heard: the page
//! gives each an id, and a banner opened comes back to it by that id. What
//! the banner told of is the page's to know.
//!
//! Where we cannot send — a dev build, another system — the page sends
//! through `tauri-plugin-notification` instead, whose banner opens the app
//! and says nothing of the click.

use tauri::{AppHandle, Runtime};

#[cfg(target_os = "macos")]
// The interface is deprecated since macOS 11 and still the one every banner
// of ours goes through, the plugin's too; its successor asks the person for a
// permission anew.
#[allow(deprecated)]
mod macos;

/// The one event the page hears of a banner opened by, its id the payload —
/// the IPC contract with `src/ipc/notify.ts`.
#[cfg(target_os = "macos")]
const OPENED_EVENT: &str = "deck://banner-opened";

/// Show a banner, heard by `id` when it is opened. False: it is not ours to
/// send, and nothing was shown. Sync, so on the main thread, which the center
/// tells of a click on.
#[tauri::command]
pub fn banner_show<R: Runtime>(app: AppHandle<R>, id: String, title: String, body: Option<String>) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::show(&app, &id, &title, body.as_deref())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, id, title, body);
        false
    }
}
