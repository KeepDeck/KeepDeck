import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** Read the native label immediately after window.open. Each opening has
 * its own label. A window that has already closed has none. */
export function dockWindowId(): Promise<string | null> {
  return invoke<string | null>("dock_window_id");
}

/** A late request for a previous opening leaves the current one alone. */
export function closeDockWindow(id: string): Promise<void> {
  return invoke<void>("close_dock_window", { id });
}

/** True only if focus moved from the window that requested the preview. */
export function focusDockPreview(id: string, show: boolean): Promise<boolean> {
  return invoke<boolean>("focus_dock_preview", { id, show });
}

/** Subscribe before opening. Match the label to the opening being shown. */
export async function onDockWindowClosed(callback: (id: string) => void): Promise<() => void> {
  return getCurrentWindow().listen<string>("dock-window-closed", ({ payload }) => callback(payload));
}
