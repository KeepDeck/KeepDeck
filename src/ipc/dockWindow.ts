import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** The command submits a request. Only the matching native event completes it. */
export function closeDockWindow(id: string): Promise<void> {
  return invoke<void>("close_dock_window", { id });
}

export function focusDockPreview(id: string, show: boolean): Promise<boolean> {
  return invoke<boolean>("focus_dock_preview", { id, show });
}

export type DockWindowEvent = "ready" | "closed" | "refused";

/** Install all three listeners before exposing the Window action. */
export async function onDockWindowEvent(
  receive: (event: DockWindowEvent, id: string) => void,
): Promise<() => void> {
  const owner = getCurrentWindow();
  const off: Array<() => void> = [];
  const dispose = () => { for (const stop of off.splice(0)) stop(); };
  try {
    for (const event of ["ready", "closed", "refused"] as const) {
      off.push(await owner.listen<string>(`dock-window-${event}`, ({ payload }) => receive(event, payload)));
    }
    return dispose;
  } catch (error) {
    dispose();
    throw error;
  }
}
