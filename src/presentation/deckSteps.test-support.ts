import { initialDeckState, type DeckAction, type DeckState, type WorkspaceView } from "../domain/deck";
import { team } from "../domain/deck/reducer.testSupport";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { deckTransition } from "./stage/selection";

/** A deck on the real transition (`deckTransition`, as the deck's store
 * takes it): its state, and a transition taken on it. */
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
        folders: [{ id: "root", path: "/tmp" }],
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
      state = deckTransition(state, action);
      return state;
    },
  };
}
