import { useEffect, useRef } from "react";
import { log } from "../ipc/log";
import type { MenuAction } from "../ipc/generated/menu/MenuAction";
import { onMenuAction } from "../ipc/menu";
import { useDragManager } from "../ui/dragManager";
import { errorMessage } from "@keepdeck/plugin-api";

export interface MenuActions {
  /** File → New Workspace… (⌘N). */
  newWorkspace(): void;
  /** File → New Agent… (⌘T). */
  newAgent(): void;
  /** File → Close Agent (⌘W); in an empty workspace closes the workspace. */
  closeAgent(): void;
  /** File → Suspend Agent (⇧⌘W) — stops it, keeps the pane. */
  suspendAgent(): void;
  /** View → Toggle Maximize Agent (⇧⌘M). */
  toggleMaximize(): void;
  /** View → Minimize Agent (no shortcut) — off the grid, onto the tray;
   * the last on its grid is refused by the door that minimizes. */
  minimizeAgent(): void;
  /** View → Tasks (⇧⌘T), in the menu while the task board is on. */
  openTasks(): void;
  /** View → Toggle Tools (⌘J). */
  toggleTools(): void;
  /** View → Pin/Unpin Tools (⇧⌘J). */
  toggleToolsPin(): void;
  /** Settings… (⌘,) — the app submenu on macOS, File elsewhere ([F6]). */
  openSettings(): void;
}

/** Do what the menu's `action` asks. Every action has its case: a new one
 * the menu tells does not compile here until it is given one. */
function perform(action: MenuAction, actions: MenuActions): void {
  switch (action) {
    case "newWorkspace":
      return actions.newWorkspace();
    case "newAgent":
      return actions.newAgent();
    case "closeAgent":
      return actions.closeAgent();
    case "suspendAgent":
      return actions.suspendAgent();
    case "toggleMaximize":
      return actions.toggleMaximize();
    case "minimizeAgent":
      return actions.minimizeAgent();
    case "openTasks":
      return actions.openTasks();
    case "toggleTools":
      return actions.toggleTools();
    case "toggleToolsPin":
      return actions.toggleToolsPin();
    case "openSettings":
      return actions.openSettings();
    default: {
      const unknown: never = action;
      log.warn("web:menu", `a menu action the page does not know: ${JSON.stringify(unknown)}`);
    }
  }
}

/**
 * Bind the native menu's items to the given actions. The menu owns the
 * accelerators (macOS resolves them before the webview sees the key), so an
 * item arrives as the one menu event, its action the payload. An item
 * chosen first ends the pointer drag under way, if one is, and is done
 * after. The subscription mounts once; a ref keeps it calling the latest
 * actions, whose guards close over fresh render state.
 */
export function useMenuHotkeys(actions: MenuActions) {
  const drags = useDragManager();
  const ref = useRef(actions);
  ref.current = actions;
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    onMenuAction((action) => {
      drags.cancel("menu");
      perform(action, ref.current);
    })
      .then((un) => {
        if (cancelled) un();
        else unlisten = un;
      })
      .catch((e) => log.warn("web:menu", `subscribing to the menu failed: ${errorMessage(e)}`));
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [drags]);
}
