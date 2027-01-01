import type { AgentInfo } from "../agents";
import { createWorkspaceInstance } from "../workspaceInstance";
import type { Pane } from "./panes";
import { team } from "./reducer.testSupport";
import type { Team } from "./teams";
import type { Workspace } from "./workspaces";

/**
 * The deck the hotkeys' targets are asked about: the agents a pane's title
 * is told by, a workspace of panes on its teams, and ws-1's view with its
 * team open.
 */

/** The agents a pane's display title is told by. */
export const agents: AgentInfo[] = [
  {
    id: "claude",
    label: "Claude Code",
    command: "claude",
    features: [],
    installed: true,
    path: null,
  },
];

/** A pane literal as the cases write it: the agent defaults to claude and
 * the seat to team-1 here, once, rather than at every call site. */
export type PaneSeed = Omit<Pane, "agentType" | "team"> & Partial<Pick<Pane, "agentType" | "team">>;

/** A workspace with one team, `team-1`, and every pane on it — a hotkey
 * only ever targets a pane inside the open team, so that is where the
 * cases live. A pane's role is its own id: unique, which is all that is
 * asked of it here. */
export const ws = (id: string, panes: PaneSeed[], teams: Team[] = [team("team-1")]): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name: id,
  folders: [{ id: "root", path: "/tmp" }],
  worktreeBaseDir: null,
  teams,
  panes: panes.map((pane) => ({ agentType: "claude" as const, ...pane, team: pane.team ?? { teamId: "team-1", role: pane.id, roleId: null } })),
});

/** ws-1's view with team-1 open, plus whatever the case sets. */
export const v = (view: Record<string, unknown> = {}) => ({ "ws-1": { teamOpen: "team-1", ...view } });
