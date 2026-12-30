import type { Pane } from "../domain/deck";
import { paneRunsYolo, paneYoloStart, type PaneYoloStart } from "../presentation/paneYolo";
import type { AgentOrchestrator } from "./agentOrchestrator";
import type { AgentStatusTracker } from "./agentStatusTracker";
import { usePaneMode } from "./usePaneMode";

/**
 * Whether ONE pane wears the YOLO badge — the presentation's answer, fed the
 * agent's own word from the status tracker. One hook for every surface that
 * shows the badge, so the grid and the tray cannot answer differently.
 */
export function usePaneRunsYolo(paneId: string, start: PaneYoloStart): boolean {
  return paneRunsYolo({ said: usePaneMode(paneId), ...start });
}

/** The badge's answer for any pane, at the moment of asking — for a fork,
 * which starts from how its source runs now. */
export function paneYoloReader(
  statusTracker: Pick<AgentStatusTracker, "getSnapshot">,
  orchestrator: Pick<AgentOrchestrator, "getView">,
): (pane: Pane) => boolean {
  return (pane) =>
    paneRunsYolo({
      said: statusTracker.getSnapshot().modes.get(pane.id) ?? null,
      ...paneYoloStart(pane.yolo, orchestrator.getView().specs[pane.id]),
    });
}
