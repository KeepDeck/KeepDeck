import type { PluginManager } from "./pluginManager";
import { findWorkspace, findWorkspaceByRef, type DeckState, type Workspace } from "../domain/deck";
import type {
  NotificationSource,
  NotificationWorkspace,
} from "../domain/notifications";

/** Resolve a notification's workspace lifetime — id AND instance, never the id alone. */
export function workspaceForNotification(
  workspaces: Workspace[],
  ref: NotificationWorkspace,
): Workspace | null {
  return findWorkspaceByRef(workspaces, ref) ?? null;
}

/** A view command validates the complete destination before bringing its
 * workspace forward. Workspace-only notifications keep their direct path. */
export function followPluginNotification(
  source: Extract<NotificationSource, { type: "plugin" }>,
  state: Pick<DeckState, "workspaces" | "activeId">,
  reveal: PluginManager["revealPluginView"],
  select: (id: string) => void,
): boolean {
  const target = source.workspace
    ? workspaceForNotification(state.workspaces, source.workspace)
    : findWorkspace(state.workspaces, state.activeId);
  if (!target || target.archived) return false;
  if (source.viewId !== undefined) {
    return reveal({ id: target.id, instance: target.instance }, source.pluginId, source.viewId);
  }
  if (source.workspace) select(target.id);
  return true;
}

/** Resolve only Settings destinations. More precise pane, workspace and dock
 * targets stay with App's deck navigation. Plugin ids are host-owned, so a
 * plugin notification cannot redirect to another plugin's page. */
export function settingsSectionForNotification(
  source: NotificationSource,
  preciseTargetResolved = true,
): string | null {
  if (source.type === "app") return "updates";
  if (
    source.type === "plugin" &&
    ((source.workspace === undefined && source.viewId === undefined) ||
      !preciseTargetResolved)
  ) {
    return `plugin:${source.pluginId}`;
  }
  return null;
}
