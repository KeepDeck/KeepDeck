import { useEffect } from "react";
import { errorMessage } from "@keepdeck/plugin-api";
import { log } from "../ipc/log";
import { showTasksInMenu } from "../ipc/menu";

/**
 * Keep View → Tasks in the native menu while the app offers the task board.
 * Null before the settings have loaded: the menu starts without the item,
 * so there is nothing to tell yet.
 */
export function useTasksMenuItem(offered: boolean | null): void {
  useEffect(() => {
    if (offered === null) return;
    showTasksInMenu(offered).catch((e) => log.warn("web:menu", `showing Tasks in the menu failed: ${errorMessage(e)}`));
  }, [offered]);
}
