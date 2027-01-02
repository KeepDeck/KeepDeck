import { teamsOf } from "./teams/collection";
import type { Project } from "./projects";

/** The agent a per-agent hotkey acts on: its project, its pane, and the
 * label a confirm dialog names it by. */
export interface PaneTarget {
  projectId: string;
  paneId: string;
  label: string;
}

/** What the close hotkey should close: an agent pane (with its confirm-dialog
 * label) or, in an empty project, the project itself. */
export type CloseTarget =
  | { kind: "agent"; projectId: string; paneId: string; label: string }
  | { kind: "project"; projectId: string };

/**
 * What ⌘W targets: the agent a per-agent hotkey acts on, `pane` — the stage
 * names it (`paneHotkeyTarget`, presentation/stage/hotkeyTargets.ts), the
 * same agent ⇧⌘W would act on, and never one that is not on screen, so a
 * habituated confirm cannot close an agent the person does not see. An
 * empty project — no team, no pane — has nothing but itself to close, so
 * ⌘W targets the project — same as the project menu's Close. Otherwise
 * the agent, or null when there is none in front of the person (`pane`
 * null). Null too when there is no active project. Pure.
 */
export function closeHotkeyTarget(
  projects: Project[],
  activeId: string,
  pane: PaneTarget | null,
): CloseTarget | null {
  const project = projects.find((w) => w.id === activeId);
  if (!project) return null;
  if (project.panes.length === 0 && teamsOf(project).length === 0) {
    return { kind: "project", projectId: project.id };
  }
  return pane && { kind: "agent", ...pane };
}
