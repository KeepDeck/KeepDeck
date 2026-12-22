import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { MenuAction } from "./generated/menu/MenuAction";

/** The one webview event the native menu tells its items by — the IPC
 * contract with `src-tauri/src/menu.rs` (MENU_EVENT): the item's action is
 * its payload. The hotkey accelerators live on menu items because macOS
 * resolves them at the menu layer: a ⌘W keydown never reaches the webview,
 * it arrives as this event. */
export const MENU_EVENT = "deck://menu";

/** Hear each item of the native menu as its action; resolves to an unlisten fn. */
export function onMenuAction(handler: (action: MenuAction) => void): Promise<() => void> {
  return listen<MenuAction>(MENU_EVENT, ({ payload }) => handler(payload));
}

/** Put View → Tasks into the native menu, or take it out. Told the same
 * again, the menu stays as it is. */
export function showTasksInMenu(shown: boolean): Promise<void> {
  return invoke("menu_show_tasks", { shown });
}
