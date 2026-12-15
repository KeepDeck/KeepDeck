/**
 * Bringing a pane back onto its grid — the one rule of a "back", whoever
 * asks for it (a show, a reveal, a shape's outcome): every reason it is off
 * the grid taken off, each by that reason's own step; the pane selected
 * when it takes the keyboard; and its grid's maximize ended, so it is seen.
 * And the maximize's own moves, whoever makes them: a member on loan to it
 * kept on the stage (`keepOn`), at once when its grid shows no maximize and
 * another member comes to stand beside it (`settleLoneLoanOn`); and the
 * spotlight flipped (`flipSpotlightOn`) — the one way the stage moves it,
 * so a loan it ends never leaves the selection on a member back on the
 * shelf. The deck's transitions only write: the minimized list, the tray,
 * the selection and the spotlights, each on its own.
 */
import { findPane, findWorkspace, hiddenBy, stagePanes, type DeckState } from "../../domain/deck";
import { teamAsk } from "./frameKey";
import { loneLoan, onLoan, resolveSelectedPaneId, standsOnGrid, visiblePanes } from "./onStage";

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

/** Every reason `paneId` is off its grid taken off, each by its own step.
 * Whether one was. */
function takeReasonsOff(
  steps: Pick<UnhideSteps, "getSnapshot" | "unminimize" | "unsuspend">,
  workspaceId: string,
  paneId: string,
): boolean {
  const reasons = hiddenBy(steps.getSnapshot().viewByWs[workspaceId], paneId);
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
  return reasons.length > 0;
}

/** Bring `paneId` back: every reason it is off the grid taken off
 * (`takeReasonsOff`); then — when one was — the pane selected when it takes
 * the keyboard (`"take"`), and its grid's maximize ended, so it is seen. A
 * pane with no reason to be off the grid changes nothing. */
export function unhideOn(steps: UnhideSteps, workspaceId: string, paneId: string, keyboard: "take" | "leave"): void {
  if (!takeReasonsOff(steps, workspaceId, paneId)) return;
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

/** The steps the spotlight is flipped by: the spotlight, and the selection
 * a loan it ends repairs. */
export type SpotlightSteps = Pick<UnhideSteps, "getSnapshot" | "spotlight" | "selectPane">;

/** End the maximize of `teamId`'s grid as the stage shows it, if one is up:
 * its holder gives the spotlight back (`flipSpotlightOn`) — one on loan to
 * it back to the shelf. Read as the deck stands now — after whatever came
 * back — so a key a grid of one masked, which springs up the moment a pane
 * stands beside it, goes too. */
export function endMaximizeOn(steps: SpotlightSteps, workspaceId: string, teamId: string): void {
  const up = maximizedOn(steps.getSnapshot(), workspaceId, teamId);
  if (up !== null) flipSpotlightOn(steps, workspaceId, up);
}

/**
 * `paneId`'s grid's spotlight flipped: taken, or given back when it holds
 * it. A member on loan to the maximize (`onLoan`) whose loan this ends —
 * the spotlight given back, or taken by another — goes back to the shelf
 * for the reasons it kept; when it held the selection, the selection goes
 * to the first member standing on the grid in the deck's order, as a
 * member minimized away leaves it, so the keys go where the person sees.
 * The one way the stage moves a spotlight: no end of a loan is left to a
 * caller to repair.
 */
export function flipSpotlightOn(steps: SpotlightSteps, workspaceId: string, paneId: string): void {
  const before = steps.getSnapshot().viewByWs[workspaceId];
  steps.spotlight(workspaceId, paneId);
  const { workspaces, viewByWs } = steps.getSnapshot();
  const view = viewByWs[workspaceId];
  const selected = before?.select;
  const ws = findWorkspace(workspaces, workspaceId);
  // Only a loan this flip ended takes the selected member off its grid.
  if (selected === undefined || ws === undefined || !standsOnGrid(before, selected) || standsOnGrid(view, selected)) return;
  const first = visiblePanes(stagePanes(ws, view), view)[0];
  if (first !== undefined) steps.selectPane(workspaceId, first.id);
}

/** Keep a member on loan to its grid's maximize (`onLoan`) on the stage:
 * every reason it was off the grid taken off (`takeReasonsOff`), the
 * maximize it stands in left as it is — so it stays when the maximize
 * ends. Nothing for a member on no loan. */
export function keepOn(
  steps: Pick<UnhideSteps, "getSnapshot" | "unminimize" | "unsuspend">,
  workspaceId: string,
  paneId: string,
): void {
  if (onLoan(steps.getSnapshot().viewByWs[workspaceId], paneId)) takeReasonsOff(steps, workspaceId, paneId);
}

/** A loan its grid shows no maximize for (`loneLoan` on `teamId`'s grid) —
 * its member standing there alone, a plain tile to the person — kept on
 * the stage: the member kept (`keepOn`), and the masked spotlight it holds
 * given back (`flipSpotlightOn`), so no one goes back to the shelf. Taken
 * before another member stands beside it, where that maximize would spring
 * up and its end send the member to the shelf the person never saw it
 * leave. Read off `seen`, the deck as the person saw it: as it stands, or
 * as it stood before the steps already taken on it. The member alone was
 * the one the person saw selected, whatever selection the deck stored —
 * a minimize away leaves none — so it is kept selected once another stands
 * beside it, and the keys still go where the person sees. */
export function settleLoneLoanOn(
  steps: SpotlightSteps & Pick<UnhideSteps, "unminimize" | "unsuspend">,
  workspaceId: string,
  teamId: string,
  seen: DeckState = steps.getSnapshot(),
): void {
  const ws = findWorkspace(seen.workspaces, workspaceId);
  const held = ws ? loneLoan(ws, seen.viewByWs[workspaceId], teamId) : null;
  if (ws === undefined || held === null) return;
  const view = seen.viewByWs[workspaceId];
  const selectedSeen = resolveSelectedPaneId(stagePanes(ws, view), view);
  keepOn(steps, workspaceId, held);
  flipSpotlightOn(steps, workspaceId, held);
  if (selectedSeen === held && view?.select !== held) steps.selectPane(workspaceId, held);
}
