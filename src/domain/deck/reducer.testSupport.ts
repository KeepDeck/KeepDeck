import { idleReadsAsStopped, suspensionWriteBlock } from "./panes";
import { createWorkspaceInstance } from "../workspaceInstance";
import { initialDeckState, type DeckState } from "./reducer";
import { findTeam, teamActsOf, type Team, type TeamActFacts, type TeamActs } from "./teams";
import type { Workspace } from "./workspaces";

/** A team on the workspace root, named after its id. */
export const team = (id: string): Team => ({
  id,
  name: id,
  location: { kind: "attached", cwd: "/tmp" },
});

/** A workspace whose panes are all on ONE team, on its root — every agent
 * is on a team, and this is the shape most of the view's transitions are
 * asked about, since a highlight only ever lives inside an open team. Each
 * pane's role is its own id: unique, which is all the reducer asks of a
 * role. */
export const teamedWorkspace = (
  id: string,
  paneIds: string[],
  teamId = "team-1",
): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name: id,
  cwd: "/tmp",
  worktreeBaseDir: null,
  teams: [team(teamId)],
  panes: paneIds.map((paneId) => ({
    id: paneId,
    agentType: "claude",
    team: { teamId, role: paneId, roleId: null },
  })),
});

/** The same workspace on its root team, named after the workspace. */
export const workspace = (id: string, paneIds: string[]): Workspace =>
  teamedWorkspace(id, paneIds, `team-${id}`);

export const deckState = (partial: Partial<DeckState>): DeckState => ({
  ...initialDeckState,
  ...partial,
});

/** A stage's `teamActsOf` over `workspaces` — the orchestrator's answer
 * with every folder present, every agent installed, no suspend reaping,
 * nothing known of any agent's process, every wake by name taken and no
 * word from the machine yet, unless `facts` says otherwise. */
export const teamActsIn =
  (workspaces: readonly Workspace[], facts: Partial<TeamActFacts> & { suspending?(id: string): boolean } = {}) =>
  (wsId: string, teamId: string): TeamActs | null => {
    const ws = workspaces.find((candidate) => candidate.id === wsId);
    return ws && findTeam(ws, teamId)
      ? teamActsOf(ws, teamId, {
          blocked: () => false,
          agentAvailable: () => true,
          suspendBlock(id) {
            if (facts.suspending?.(id)) return "in-flight";
            const pane = ws.panes.find((pane) => pane.id === id);
            if (!pane) return "busy";
            return idleReadsAsStopped(pane.idle, facts.blocked?.(id) ?? false) ? "stopped" : suspensionWriteBlock(ws, pane);
          },
          reach: () => null,
          canWake: () => true,
          gates: () => null,
          ...facts,
        })
      : null;
  };
