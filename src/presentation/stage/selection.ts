/**
 * Where the highlight stands after the deck changes who the stage shows.
 *
 * The deck only writes what a transition does — a pane closed, a team
 * opened, a pane hidden, a workspace put on screen; which pane is selected
 * after it is decided here, once, among the panes the stage shows
 * (`shownSelection`): a pane hidden, on another team, or behind a maximize
 * never keeps it. The deck's store takes each transition through
 * `deckTransition`, so the selection lands in the same change as the
 * transition itself — on a draft of the deck's one queue of writes as on
 * the deck — and nothing reads a deck between the two.
 */
import { deckReducer, findWorkspace, stagePanes, type DeckAction, type DeckState } from "../../domain/deck";
import { shownSelection } from "./onStage";

/** The workspace whose selection `action` settles in `next`, the deck it
 * made — and whether the person lands on it (a workspace put on screen, a
 * team opened: given the first pane shown when it had none) — or null for
 * a transition that moves nobody off the stage. A maximize taken moves
 * the rest of its grid off it, and one given back ends a loan it held; a
 * pane brought back off the shelf moves nobody: the selection stays where
 * it stood, as an Undo that brings panes back without the keyboard leaves
 * it. */
function settledBy(next: DeckState, action: DeckAction): { wsId: string; landing: boolean } | null {
  switch (action.type) {
    case "selectWorkspace":
    case "createWorkspace":
    case "closeWorkspace":
    case "archiveWorkspace":
    case "restoreWorkspace":
      return { wsId: next.activeId, landing: true };
    case "openTeam":
      return { wsId: action.wsId, landing: true };
    case "toggleMinimize":
      return next.viewByWs[action.wsId]?.minimized?.includes(action.paneId) ? { wsId: action.wsId, landing: false } : null;
    case "closeAgent":
    case "moveSuspendedToTray":
    case "toggleFocus":
      return { wsId: action.wsId, landing: false };
    default:
      return null;
  }
}

/** `action` taken on `state` (`deckReducer`), and the selection of the
 * workspace it settles (`settledBy`) put among the panes the stage shows
 * after it (`shownSelection`). The team open opened again is a landing
 * though the deck stood as it asks; any other transition that changed
 * nothing — a refused one among them — hands the same state back, as does
 * a landing whose selection stands. */
export function deckTransition(state: DeckState, action: DeckAction): DeckState {
  const next = deckReducer(state, action);
  const settled = settledBy(next, action);
  const reopened = action.type === "openTeam" && state.viewByWs[action.wsId]?.teamOpen === action.teamId;
  if (settled === null || (next === state && !reopened)) return next;
  const ws = findWorkspace(next.workspaces, settled.wsId);
  if (ws === undefined) return next;
  const view = next.viewByWs[settled.wsId];
  return deckReducer(next, { type: "selectPane", wsId: settled.wsId, paneId: shownSelection(stagePanes(ws, view), view, settled.landing) });
}
