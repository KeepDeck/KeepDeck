import { deckReducer, initialDeckState, type DeckAction, type DeckState, type WorkspaceView } from "../domain/deck";
import { team } from "../domain/deck/reducer.testSupport";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import type { PaneSelectionPort, RevealSteps } from "./paneViewActions";
import type { MinimizeSteps } from "./stage/minimize";

/** A deck on the real reducer: its state, and a transition taken on it. */
export interface ReducedDeck {
  getSnapshot(): DeckState;
  dispatch(action: DeckAction): DeckState;
}

/**
 * One workspace, ws-1, on screen: three panes on team-1, which is open — or,
 * `apart`, pane-2 on a team of its own, team-2, with team-1 (pane-1 and
 * pane-3) still the open one. Three, so a maximize on team-1 still stands
 * with one of them off the grid: a grid of one shows no maximize.
 */
export function deckWith(view: WorkspaceView = {}, apart = false): ReducedDeck {
  let state: DeckState = {
    ...initialDeckState,
    workspaces: [
      {
        id: "ws-1",
        instance: createWorkspaceInstance(),
        name: "Workspace",
        cwd: "/tmp",
        worktreeBaseDir: null,
        teams: apart ? [team("team-1"), team("team-2")] : [team("team-1")],
        panes: [
          { id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
          { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: apart ? "team-2" : "team-1", role: apart ? "lead" : "impl-1" } },
          { id: "pane-3", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-2" } },
        ],
      },
    ],
    activeId: "ws-1",
    viewByWs: { "ws-1": { teamOpen: "team-1", ...view } },
  };
  return {
    getSnapshot: () => state,
    dispatch(action) {
      state = deckReducer(state, action);
      return state;
    },
  };
}

/** The steps a show, a reveal or a landing takes, each its deck transition
 * on `deck` — as the stage's writer takes them on its draft. */
export const stepsOn = (deck: ReducedDeck): RevealSteps & PaneSelectionPort => ({
  getSnapshot: deck.getSnapshot,
  open: (wsId, teamId) => deck.dispatch({ type: "openTeam", wsId, teamId }),
  unminimize: (wsId, paneId) => deck.dispatch({ type: "toggleMinimize", wsId, paneId }),
  unsuspend: (wsId, paneId) => deck.dispatch({ type: "restoreSuspendedPane", wsId, paneId }),
  spotlight: (wsId, paneId) => deck.dispatch({ type: "toggleFocus", wsId, paneId }),
  selectWorkspace: (id) => deck.dispatch({ type: "selectWorkspace", id }),
  selectPane: (wsId, paneId) => deck.dispatch({ type: "selectPane", wsId, paneId }),
});

/** The steps of `stepsOn` and a minimize, the deck's own, on `deck` — as
 * the stage's writer takes a minimize on its draft. */
export const minimizeStepsOn = (deck: ReducedDeck): RevealSteps & PaneSelectionPort & MinimizeSteps => ({
  ...stepsOn(deck),
  minimize: (wsId, paneId) => deck.dispatch({ type: "toggleMinimize", wsId, paneId }),
});
