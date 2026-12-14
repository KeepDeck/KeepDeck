import { teamsOf } from "./teams/collection";
import type { Workspace } from "./workspaces";

/** The agent a per-agent hotkey acts on: its workspace, its pane, and the
 * label a confirm dialog names it by. */
export interface PaneTarget {
  wsId: string;
  paneId: string;
  label: string;
}

/** What the close hotkey should close: an agent pane (with its confirm-dialog
 * label) or, in an empty workspace, the workspace itself. */
export type CloseTarget =
  | { kind: "agent"; wsId: string; paneId: string; label: string }
  | { kind: "workspace"; wsId: string };

/**
 * What ⌘W targets: the agent a per-agent hotkey acts on, `pane` — the stage
 * names it (`paneHotkeyTarget`, presentation/stage/hotkeyTargets.ts), the
 * same agent ⇧⌘W would act on, and never one that is not on screen, so a
 * habituated confirm cannot close an agent the person does not see. An
 * empty workspace — no team, no pane — has nothing but itself to close, so
 * ⌘W targets the workspace — same as the workspace menu's Close. Otherwise
 * the agent, or null when there is none in front of the person (`pane`
 * null). Null too when there is no active workspace. Pure.
 */
export function closeHotkeyTarget(
  workspaces: Workspace[],
  activeId: string,
  pane: PaneTarget | null,
): CloseTarget | null {
  const ws = workspaces.find((w) => w.id === activeId);
  if (!ws) return null;
  if (ws.panes.length === 0 && teamsOf(ws).length === 0) {
    return { kind: "workspace", wsId: ws.id };
  }
  return pane && { kind: "agent", ...pane };
}
