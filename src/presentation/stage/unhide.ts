/**
 * Bringing a pane back onto its grid — the one rule of a "back", whoever
 * asks for it (a show, a reveal, a shape's outcome): every reason it is off
 * the grid taken off, each by that reason's own step; the pane selected
 * when it takes the keyboard; and its grid's maximize ended, so it is seen.
 * The deck's transitions only write: the minimized list, the tray, the
 * selection and the spotlights, each on its own.
 */
import { findPane, findWorkspace, hiddenBy, type DeckState } from "../../domain/deck";
import { teamAsk } from "./frameKey";

/** The steps a pane is brought back by, over the deck they are taken on:
 * each reason it is hidden taken off, the spotlight given back, the pane
 * selected. */
export interface UnhideSteps {
  getSnapshot(): DeckState;
  unminimize(workspaceId: string, paneId: string): void;
  unsuspend(workspaceId: string, paneId: string): void;
  spotlight(workspaceId: string, paneId: string): void;
  selectPane(workspaceId: string, paneId: string): void;
}

/** Bring `paneId` back: every reason it is off the grid taken off, each by
 * its own step; then — when one was — the pane selected when it takes the
 * keyboard (`"take"`), and its grid's maximize ended, so it is seen. A pane
 * on the grid already changes nothing. */
export function unhideOn(steps: UnhideSteps, workspaceId: string, paneId: string, keyboard: "take" | "leave"): void {
  const reasons = hiddenBy(steps.getSnapshot().viewByWs[workspaceId], paneId);
  if (reasons.length === 0) return;
  // A pane can carry both after a suspend from the grid — and the switch is
  // exhaustive, so a reason the layout learns to honour cannot be one a
  // "back" forgets.
  for (const reason of reasons) {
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
  if (keyboard === "take") steps.selectPane(workspaceId, paneId);
  // A maximized OTHER pane would keep the one brought back hidden the moment
  // its chip goes.
  const team = findPane(steps.getSnapshot().workspaces, workspaceId, paneId)?.team.teamId;
  if (team !== undefined) endMaximizeOn(steps, workspaceId, team);
}

/** The pane maximized on `teamId`'s grid as the stage shows it — the
 * frame's own reading (`teamAsk`): a grid of one shows none — or null. */
export function maximizedOn(state: DeckState, workspaceId: string, teamId: string): string | null {
  const ws = findWorkspace(state.workspaces, workspaceId);
  return ws ? teamAsk(ws, state.viewByWs[workspaceId], teamId).view.maximized : null;
}

/** End the maximize of `teamId`'s grid as the stage shows it, if one is up:
 * its holder gives the spotlight back. Read as the deck stands now — after
 * whatever came back — so a key a grid of one masked, which springs up the
 * moment a pane stands beside it, goes too. */
export function endMaximizeOn(steps: Pick<UnhideSteps, "getSnapshot" | "spotlight">, workspaceId: string, teamId: string): void {
  const up = maximizedOn(steps.getSnapshot(), workspaceId, teamId);
  if (up !== null) steps.spotlight(workspaceId, up);
}
