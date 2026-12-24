//! The native application menu.
//!
//! Replaces Tauri's default menu so the deck owns its hotkeys: ⌘N creates a
//! workspace, ⌘T spawns an agent, ⌘W closes the selected one (an empty
//! workspace: the workspace itself), ⇧⌘W suspends it, ⇧⌘M toggles its
//! maximize, View → Minimize Agent (no chord) minimizes it, ⇧⌘T opens Tasks
//! while the board is on, and ⌘, opens Settings. The default menu binds ⌘W
//! to "Close Window", and macOS resolves menu accelerators before the
//! webview ever sees the key — so the deck can only own these chords by
//! owning the menu.
//! The custom items don't act here: each is told to the webview as the one
//! menu event, its action the payload, and the React side — which knows
//! what's open, selected, or at cap — acts on it.

use serde::Serialize;
use tauri::menu::{Menu, MenuItem, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Runtime};
use ts_rs::TS;

/// What an item of ours asks the page to do: the payload of the one menu
/// event, read on the page as the generated `MenuAction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "menu/")]
pub enum MenuAction {
    /// File → New Workspace… (⌘N).
    NewWorkspace,
    /// File → New Agent… (⌘T).
    NewAgent,
    /// File → Close Agent (⌘W).
    CloseAgent,
    /// File → Suspend Agent (⇧⌘W).
    SuspendAgent,
    /// View → Toggle Maximize Agent (⇧⌘M).
    ToggleMaximize,
    /// View → Minimize Agent (no shortcut).
    MinimizeAgent,
    /// View → Tasks (⇧⌘T), there while the task board is on.
    OpenTasks,
    /// Settings… (⌘,) — the app submenu on macOS, File elsewhere.
    OpenSettings,
}

/// The one webview event every item of ours is told by, its action the
/// payload; mirrored in `src/ipc/menu.ts`.
pub const MENU_EVENT: &str = "deck://menu";

/// The View submenu's id: `menu_show_tasks` finds it by this.
const VIEW: &str = "view";

impl MenuAction {
    /// Every action: the list an item is heard by (`event_for`). A test holds
    /// it to the page's generated `MenuAction`, which names every variant, so
    /// an action left out of it fails that test rather than going unheard.
    const ALL: [MenuAction; 8] = [
        MenuAction::NewWorkspace,
        MenuAction::NewAgent,
        MenuAction::CloseAgent,
        MenuAction::SuspendAgent,
        MenuAction::ToggleMaximize,
        MenuAction::MinimizeAgent,
        MenuAction::OpenTasks,
        MenuAction::OpenSettings,
    ];

    /// The id its item is built with.
    fn id(self) -> &'static str {
        match self {
            MenuAction::NewWorkspace => "new-workspace",
            MenuAction::NewAgent => "new-agent",
            MenuAction::CloseAgent => "close-agent",
            MenuAction::SuspendAgent => "suspend-agent",
            MenuAction::ToggleMaximize => "toggle-maximize",
            MenuAction::MinimizeAgent => "minimize-agent",
            MenuAction::OpenTasks => "tasks",
            MenuAction::OpenSettings => "settings",
        }
    }
}

/// Build the app menu: our File items plus the standard roles. Edit keeps the
/// predefined clipboard items — macOS routes ⌘C/⌘V through the menu, so
/// dropping them would break copy/paste inside the webview. No "Close Window"
/// anywhere: its default ⌘W accelerator would collide with Close Agent.
pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let new_workspace = MenuItemBuilder::with_id(MenuAction::NewWorkspace.id(), "New Workspace…")
        .accelerator("CmdOrCtrl+N")
        .build(app)?;
    let new_agent = MenuItemBuilder::with_id(MenuAction::NewAgent.id(), "New Agent…")
        .accelerator("CmdOrCtrl+T")
        .build(app)?;
    let close_agent = MenuItemBuilder::with_id(MenuAction::CloseAgent.id(), "Close Agent")
        .accelerator("CmdOrCtrl+W")
        .build(app)?;
    // One modifier away from Close Agent, and next to it in the menu: same
    // object, softer verb. No window role claims ⇧⌘W here (the Window submenu
    // registers only minimize/maximize), and this app is
    // single-window and already owns ⌘W for a pane rather than the window.
    let suspend_agent = MenuItemBuilder::with_id(MenuAction::SuspendAgent.id(), "Suspend Agent")
        .accelerator("CmdOrCtrl+Shift+W")
        .build(app)?;
    let toggle_maximize =
        MenuItemBuilder::with_id(MenuAction::ToggleMaximize.id(), "Toggle Maximize Agent")
            .accelerator("CmdOrCtrl+Shift+M")
            .build(app)?;
    let minimize_agent =
        MenuItemBuilder::with_id(MenuAction::MinimizeAgent.id(), "Minimize Agent").build(app)?;
    let settings = MenuItemBuilder::with_id(MenuAction::OpenSettings.id(), "Settings…")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;

    let menu = Menu::new(app)?;

    // The application submenu (first slot on macOS); Settings… sits under
    // About, where macOS users expect ⌘, to live.
    #[cfg(target_os = "macos")]
    menu.append(
        &SubmenuBuilder::new(app, "KeepDeck")
            .about(Some(about()))
            .separator()
            .item(&settings)
            .separator()
            .services()
            .separator()
            .hide()
            .hide_others()
            .show_all()
            .separator()
            .quit()
            .build()?,
    )?;

    let file = SubmenuBuilder::new(app, "File")
        .item(&new_workspace)
        .item(&new_agent)
        .separator()
        .item(&suspend_agent)
        .item(&close_agent);
    // Without a macOS application submenu, Settings and Quit live in File.
    #[cfg(not(target_os = "macos"))]
    let file = file.separator().item(&settings).separator().quit();
    menu.append(&file.build()?)?;

    menu.append(
        &SubmenuBuilder::new(app, "Edit")
            .undo()
            .redo()
            .separator()
            .cut()
            .copy()
            .paste()
            .select_all()
            .build()?,
    )?;
    menu.append(
        &SubmenuBuilder::with_id(app, VIEW, "View")
            .item(&toggle_maximize)
            .item(&minimize_agent)
            .separator()
            .fullscreen()
            .build()?,
    )?;
    menu.append(
        &SubmenuBuilder::new(app, "Window")
            .minimize()
            .maximize()
            .build()?,
    )?;

    Ok(menu)
}

fn tasks_item<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<MenuItem<R>> {
    MenuItemBuilder::with_id(MenuAction::OpenTasks.id(), "Tasks")
        .accelerator("CmdOrCtrl+Shift+T")
        .build(app)
}

/// What brings an item to where it is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Insert,
    Remove,
}

/// The change an item `there` or not needs to be as it is `wanted` — none
/// when it is so already: the menu takes a second item of the same id.
fn change(there: bool, wanted: bool) -> Option<Change> {
    match (there, wanted) {
        (false, true) => Some(Change::Insert),
        (true, false) => Some(Change::Remove),
        _ => None,
    }
}

/// Put View → Tasks (⇧⌘T) into the menu, or take it out. The page tells
/// whether it offers the task board; the menu is built without the item.
#[tauri::command]
pub fn menu_show_tasks<R: Runtime>(app: AppHandle<R>, shown: bool) -> tauri::Result<()> {
    let Some(view) = app.menu().and_then(|menu| menu.get(VIEW)) else {
        return Ok(());
    };
    let Some(view) = view.as_submenu() else {
        return Ok(());
    };
    let item = view.get(MenuAction::OpenTasks.id());
    match change(item.is_some(), shown) {
        Some(Change::Insert) => view.insert(&tasks_item(&app)?, 0),
        Some(Change::Remove) => item.map_or(Ok(()), |item| view.remove(&item)),
        None => Ok(()),
    }
}

/// The action an item id names, when the item is one of ours.
fn event_for(id: &str) -> Option<MenuAction> {
    MenuAction::ALL.into_iter().find(|action| action.id() == id)
}

/// Forward a triggered item of ours to the webview as the one menu event,
/// its action the payload. Predefined items (copy, quit, …) act natively and
/// never reach it.
pub fn handle_event<R: Runtime>(app: &AppHandle<R>, id: &str) {
    if let Some(action) = event_for(id) {
        if let Err(e) = app.emit(MENU_EVENT, action) {
            log::warn!("menu: emitting {action:?} failed: {e}");
        }
    }
}

/// What the About window says beside the bundle's name and icon. Left to
/// itself it takes the version from the bundle, which holds the form Tauri
/// needs, and repeats it in brackets as the build's: an empty one takes the
/// brackets away.
#[cfg(target_os = "macos")]
fn about() -> tauri::menu::AboutMetadata<'static> {
    tauri::menu::AboutMetadata {
        version: Some(crate::release_version::current()),
        short_version: Some(String::new()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;
    use tauri::Listener;

    #[test]
    fn every_action_of_ours_is_told_from_its_own_item() {
        for action in MenuAction::ALL {
            assert_eq!(event_for(action.id()), Some(action), "{action:?}");
        }
        let ids: std::collections::HashSet<_> =
            MenuAction::ALL.into_iter().map(MenuAction::id).collect();
        assert_eq!(
            ids.len(),
            MenuAction::ALL.len(),
            "two actions share an item id"
        );
        assert_eq!(event_for("copy"), None);
    }

    #[test]
    fn an_item_is_put_in_or_taken_out_once() {
        assert_eq!(change(false, true), Some(Change::Insert));
        assert_eq!(change(true, true), None, "told twice, one item");
        assert_eq!(change(true, false), Some(Change::Remove));
        assert_eq!(change(false, false), None);
    }

    #[test]
    fn every_action_the_page_hears_is_listed_in_all() {
        // The page's `MenuAction` is generated from this enum, so its union
        // names every variant, as its payload reads on the wire.
        let wire = <MenuAction as TS>::inline(&ts_rs::Config::default());
        let mut named: Vec<&str> = wire.split(" | ").collect();
        let mut listed: Vec<String> = MenuAction::ALL
            .into_iter()
            .map(|action| serde_json::to_string(&action).unwrap())
            .collect();
        named.sort_unstable();
        listed.sort_unstable();
        assert_eq!(named, listed, "ALL names every action the page hears, once");
    }

    #[test]
    fn an_item_of_ours_is_told_as_the_one_menu_event_with_its_action() {
        let app = tauri::test::mock_app();
        let (heard, told) = mpsc::channel::<String>();
        app.listen_any(MENU_EVENT, move |event| {
            let _ = heard.send(event.payload().to_owned());
        });
        let next = || {
            told.recv_timeout(Duration::from_secs(5))
                .expect("the menu event was heard")
        };
        for action in MenuAction::ALL {
            handle_event(app.handle(), action.id());
            assert_eq!(
                next(),
                serde_json::to_string(&action).unwrap(),
                "{action:?}"
            );
        }
        // An item not ours is told nothing: the next event heard is the
        // next item of ours.
        handle_event(app.handle(), "copy");
        handle_event(app.handle(), MenuAction::NewAgent.id());
        assert_eq!(next(), "\"newAgent\"");
        assert!(told.try_recv().is_err(), "one item told once");
    }
}
