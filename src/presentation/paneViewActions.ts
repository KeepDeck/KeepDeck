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

/** Go on with `then` once the stage's write is done: a step the stage did
 * not write — its frames failed, or the runtime is gone — goes no further. */
async function onceWritten(step: Promise<StageStep>, then: () => void): Promise<void> {
  if ((await step).kind === "done") then();
}

/** Presentation policy shared by the pane's chrome and the menu hotkey. */
export function createPaneViewActions(
  stage: PaneViewStagePort,
  paneInputFocus: PaneInputFocusPort,
): PaneViewActions {
  return {
    async toggleMaximize(workspaceId, paneId) {
      // The chrome button receives browser focus before its click. Selection
      // may already be unchanged, so an explicit request must follow layout
      // — once it is written: a maximize the stage did not write asks for
      // nothing.
      await onceWritten(stage.flipMaximized(workspaceId, paneId), () => paneInputFocus.requestFocus(paneId));
    },
  };
}

/** The stage's writer, as bringing a team or a pane in front of the person
 * needs it. */
export interface PaneActivationStagePort {
  /** Open a team on its workspace's stage. */
  enterTeam(workspaceId: string, teamId: string): Promise<StageStep>;
  /** Bring a pane into view on its workspace's stage. */
  reveal(workspaceId: string, paneId: string): Promise<StageStep>;
}

/** What is in front of the person: the workspace on screen, and the pane
 * selected on it. */
export interface PaneSelectionPort {
  selectWorkspace(workspaceId: string): void;
  selectPane(workspaceId: string, paneId: string): void;
}

export interface PaneActivation {
  /** Put the person inside a team: the team open on its workspace's stage,
   * then the workspace on screen — once the team is written open, so no
   * frame shows another on the way through. A team the stage did not open
   * brings nothing forward. */
  activateTeam(workspaceId: string, teamId: string): Promise<void>;
  /** Bring one agent in front of the person: the pane revealed on its
   * workspace's stage, then the workspace on screen and the pane selected
   * and taking the keyboard — once the reveal is written, so the workspace
   * comes forward with the pane already in view, and no frame shows it at
   * its earlier level on the way through. A reveal the stage did not write
   * goes no further. */
  activatePane(workspaceId: string, paneId: string): Promise<void>;
}

/** The order a team or a pane is brought in front of the person in — each
 * step after the stage's write only once that write is done: the policy of
 * a navigation, whoever asks for it (a notification, a command, a card). */
export function createPaneActivation(
  stage: PaneActivationStagePort,
  selection: PaneSelectionPort,
  paneInputFocus: PaneInputFocusPort,
): PaneActivation {
  return {
    async activateTeam(workspaceId, teamId) {
      await onceWritten(stage.enterTeam(workspaceId, teamId), () => selection.selectWorkspace(workspaceId));
    },
    async activatePane(workspaceId, paneId) {
      await onceWritten(stage.reveal(workspaceId, paneId), () => {
        selection.selectWorkspace(workspaceId);
        selection.selectPane(workspaceId, paneId);
        paneInputFocus.requestFocus(paneId);
      });
    },
  };
}
