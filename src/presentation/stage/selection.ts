/**
 * Where the highlight stands after the deck changes who the stage shows.
 *
 * The deck only writes what a transition does — a pane closed, a team
 * opened, a pane hidden, a project put on screen; which pane is selected
 * after it is decided here, once, among the panes the stage shows
 * (`shownSelection`): a pane hidden, on another team, or behind a maximize
 * never keeps it. The deck's store takes each transition through
 * `deckTransition`, so the selection lands in the same change as the
 * transition itself — on a draft of the deck's one queue of writes as on
 * the deck — and nothing reads a deck between the two.
 */
import { deckReducer, findProject, stagePanes, type DeckAction, type DeckState } from "../../domain/deck";
import { shownSelection } from "./onStage";

/** The project whose selection `action` settles in `next`, the deck it
 * made — and whether the person lands on it (a project put on screen, a
 * team opened: given the first pane shown when it had none) — or null for
 * a transition that moves nobody off the stage. A maximize taken moves
 * the rest of its grid off it, and one given back ends a loan it held; a
 * pane brought back off the shelf moves nobody: the selection stays where
 * it stood, as an Undo that brings panes back without the keyboard leaves
 * it. */
function settledBy(next: DeckState, action: DeckAction): { projectId: string; landing: boolean } | null {
  switch (action.type) {
    case "selectProject":
    case "createProject":
    case "closeProject":
    case "archiveProject":
    case "restoreProject":
      return { projectId: next.activeId, landing: true };
    case "openTeam":
      return { projectId: action.projectId, landing: true };
    case "toggleMinimize":
      return next.viewByProject[action.projectId]?.minimized?.includes(action.paneId) ? { projectId: action.projectId, landing: false } : null;
    case "closeAgent":
    case "moveSuspendedToTray":
    case "toggleFocus":
      return { projectId: action.projectId, landing: false };
    default:
      return null;
  }
}

/** `action` taken on `state` (`deckReducer`), and the selection of the
 * project it settles (`settledBy`) put among the panes the stage shows
 * after it (`shownSelection`). The team open opened again is a landing
 * though the deck stood as it asks; any other transition that changed
 * nothing — a refused one among them — hands the same state back, as does
 * a landing whose selection stands. */
export function deckTransition(state: DeckState, action: DeckAction): DeckState {
  const next = deckReducer(state, action);
  const settled = settledBy(next, action);
  const reopened = action.type === "openTeam" && state.viewByProject[action.projectId]?.teamOpen === action.teamId;
  if (settled === null || (next === state && !reopened)) return next;
  const project = findProject(next.projects, settled.projectId);
  if (project === undefined) return next;
  const view = next.viewByProject[settled.projectId];
  return deckReducer(next, { type: "selectPane", projectId: settled.projectId, paneId: shownSelection(stagePanes(project, view), view, settled.landing) });
}
