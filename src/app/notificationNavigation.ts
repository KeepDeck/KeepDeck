import type { PluginManager } from "./pluginManager";
import { findProject, findProjectByRef, type DeckState, type Project } from "../domain/deck";
import type {
  NotificationSource,
  NotificationProject,
} from "../domain/notifications";

/** Resolve a notification's project lifetime — id AND instance, never the id alone. */
export function projectForNotification(
  projects: Project[],
  ref: NotificationProject,
): Project | null {
  return findProjectByRef(projects, ref) ?? null;
}

/** A view command validates the complete destination before bringing its
 * project forward. Project-only notifications keep their direct path. */
export function followPluginNotification(
  source: Extract<NotificationSource, { type: "plugin" }>,
  state: Pick<DeckState, "projects" | "activeId">,
  reveal: PluginManager["revealPluginView"],
  select: (id: string) => void,
): boolean {
  const target = source.project
    ? projectForNotification(state.projects, source.project)
    : findProject(state.projects, state.activeId);
  if (!target || target.archived) return false;
  if (source.viewId !== undefined) {
    return reveal({ id: target.id, instance: target.instance }, source.pluginId, source.viewId);
  }
  if (source.project) select(target.id);
  return true;
}

/** Resolve only Settings destinations. More precise pane, project and dock
 * targets stay with App's deck navigation. Plugin ids are host-owned, so a
 * plugin notification cannot redirect to another plugin's page. */
export function settingsSectionForNotification(
  source: NotificationSource,
  preciseTargetResolved = true,
): string | null {
  if (source.type === "app") return "updates";
  if (
    source.type === "plugin" &&
    ((source.project === undefined && source.viewId === undefined) ||
      !preciseTargetResolved)
  ) {
    return `plugin:${source.pluginId}`;
  }
  return null;
}
