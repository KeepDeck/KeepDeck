/**
 * Which agent a chord acts on: the one in front of the person on the stage.
 */
import type { AgentInfo } from "../../domain/agents";
import {
  paneDisplayTitle,
  stagePanes,
  visiblePanes,
  type PaneTarget,
  type Workspace,
  type WorkspaceView,
} from "../../domain/deck";

/**
 * The pane a per-agent hotkey acts on: the active workspace's selected pane,
 * or its only VISIBLE pane when nothing is selected (an unambiguous target — a
 * solo pane never even carries the selection highlight, [U2]). Minimized panes
 * are never targeted: a blind chord must not act on an agent that isn't on
 * screen. Null when there is no active workspace, or a stale/absent selection
 * leaves several candidates. Pure.
 *
 * Shared by ⌘W and ⇧⌘W so the two can never disagree about WHICH agent the
 * user meant — only about what to do with it. Suspended panes placed in the
 * tray are excluded for the same reason minimized panes are, and so is every
 * pane of a team that is not open: the candidates are the stage's slice.
 */
export function paneHotkeyTarget(
  workspaces: Workspace[],
  activeId: string,
  viewByWs: Record<string, WorkspaceView>,
  agents: AgentInfo[],
): PaneTarget | null {
  const ws = workspaces.find((w) => w.id === activeId);
  if (!ws) return null;
  const view = viewByWs[ws.id];
  const visible = visiblePanes(stagePanes(ws, view), view);
  let pane = visible.find((p) => p.id === view?.select);
  // The suspend-to-tray transition can hide the selected pane. Resolve that
  // newly-stranded selection the same way an explicit minimize does, while
  // retaining the old "ambiguous means null" rule for a genuinely
  // absent/stale selection.
  if (
    !pane &&
    view?.suspendedTray?.includes(view.select ?? "")
  ) {
    pane = visible[0];
  }
  if (!pane && visible.length === 1) pane = visible[0];
  if (!pane) return null;
  return {
    wsId: ws.id,
    paneId: pane.id,
    // The label numbers by the pane's ORIGINAL position, like the header.
    label: paneDisplayTitle(pane, ws.panes.indexOf(pane), agents),
  };
}
