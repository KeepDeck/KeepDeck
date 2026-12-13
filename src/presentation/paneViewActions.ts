import type { PaneInputFocusPort } from "./paneInputFocusController";
import { findPane, findWorkspace, hiddenBy, spotlightOn, type DeckState } from "../domain/deck";

/** The steps a pane is brought into view by, over the deck they are taken
 * on: its team opened, each reason it is hidden taken off, the spotlight
 * moved onto it. */
export interface RevealSteps {
  getSnapshot(): DeckState;
  open(workspaceId: string, teamId: string): void;
  unminimize(workspaceId: string, paneId: string): void;
  unsuspend(workspaceId: string, paneId: string): void;
  spotlight(workspaceId: string, paneId: string): void;
}

/** Bring an addressed pane into view, step by step over `steps`: the policy
 * of a reveal, whoever writes it. */
export function revealOn(steps: RevealSteps, workspaceId: string, paneId: string): void {
  // The pane's team first: a pane is only ever in front of the person
  // inside its own team, so the level moves before any marker comes
  // off — the restore below highlights the pane, and a highlight has
  // to land on the slice that is then in view.
  const team = findPane(steps.getSnapshot().workspaces, workspaceId, paneId)?.team;
  if (team) steps.open(workspaceId, team.teamId);

  // Every reason the pane is off the grid comes off by that reason's own
  // step — a pane can carry both after a suspend from the grid — and the
  // switch is exhaustive, so a reason the layout learns to honour cannot
  // be one the reveal forgets.
  for (const reason of hiddenBy(steps.getSnapshot().viewByWs[workspaceId], paneId)) {
    switch (reason) {
      case "minimized":
        steps.unminimize(workspaceId, paneId);
        break;
      case "suspendedTray":
        steps.unsuspend(workspaceId, paneId);
        break;
      default: {
        const unhandled: never = reason;
        throw new Error(`unhandled hide reason: ${String(unhandled)}`);
      }
    }
  }

  // Read again: restoring from either placement drops the maximize in the
  // reducer, and a spotlight decided from the earlier snapshot would bring
  // back a focus that was meant to go.
  const now = steps.getSnapshot();
  const ws = findWorkspace(now.workspaces, workspaceId);
  const maximized = ws ? spotlightOn(ws, now.viewByWs[workspaceId]?.focus, paneId) : null;
  if (maximized && maximized !== paneId) {
    // Preserve fullscreen semantics by switching its spotlight to the
    // addressed pane instead of silently dropping back to the grid.
    steps.spotlight(workspaceId, paneId);
  }
}

/** How a write of the stage ended: done, or failed or gone — nothing
 * written. */
export type StageStep = { kind: "done" } | { kind: "failed" } | { kind: "gone" };

/** The stage's writer, as the view's actions need it. */
export interface PaneViewStagePort {
  /** Maximize a pane on its team's grid, or bring the grid back. */
  flipMaximized(workspaceId: string, paneId: string): Promise<StageStep>;
}

export interface PaneViewActions {
  toggleMaximize(workspaceId: string, paneId: string): Promise<void>;
}

/** Presentation policy shared by the pane's chrome and the menu hotkey. */
export function createPaneViewActions(
  stage: PaneViewStagePort,
  paneInputFocus: PaneInputFocusPort,
): PaneViewActions {
  return {
    async toggleMaximize(workspaceId, paneId) {
      const written = await stage.flipMaximized(workspaceId, paneId);
      // The chrome button receives browser focus before its click. Selection
      // may already be unchanged, so an explicit request must follow layout
      // — once it is written: a maximize the stage did not write asks for
      // nothing.
      if (written.kind === "done") paneInputFocus.requestFocus(paneId);
    },
  };
}
