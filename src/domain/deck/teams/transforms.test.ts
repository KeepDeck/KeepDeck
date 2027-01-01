import { describe, expect, it } from "vitest";
import { createWorkspaceInstance } from "../../workspaceInstance";
import type { Pane } from "../panes/model";
import type { Team } from "./model";
import type { Workspace } from "../workspaces";
import { findTeamByName, teamOfPane } from "./collection";
import { mapWorkspaceTeams, setMembership } from "./transforms";

/** Agent `id` on the root team of the workspace `base` builds. */
const pane = (id: string): Pane => ({ id, agentType: "claude", team: { roleId: null, teamId: "team-r", role: id } });

const workspace = (id: string, panes: Pane[], over: Partial<Workspace> = {}): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name: id,
  folders: [{ id: "root", path: `/${id}` }],
  worktreeBaseDir: null,
  panes,
  ...over,
});

describe("setMembership", () => {
  const base = () => [
    workspace("ws-1", [pane("pane-1"), pane("pane-2")], {
      teams: [
        { id: "team-r", name: "ws-1", location: { kind: "attached", cwd: "/ws-1" } },
        { id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } },
      ],
    }),
  ];

  it("moves a membership to another team by id, and touches no other pane", () => {
    const start = base();
    const next = setMembership(start, "ws-1", "pane-1", { roleId: null, teamId: "team-1", role: "lead" });
    expect(next[0].panes[0].team).toEqual({ roleId: null, teamId: "team-1", role: "lead" });
    expect(next[0].panes[1]).toBe(start[0].panes[1]);
  });

  it("returns the SAME array for a no-op, in every direction", () => {
    const start = base();
    expect(setMembership(start, "ws-1", "pane-1", { roleId: null, teamId: "team-r", role: "pane-1" })).toBe(start);
    expect(setMembership(start, "ws-9", "pane-1", { roleId: null, teamId: "team-1", role: "lead" })).toBe(start);
    expect(setMembership(start, "ws-1", "pane-9", { roleId: null, teamId: "team-1", role: "lead" })).toBe(start);
    const on = setMembership(start, "ws-1", "pane-1", { roleId: null, teamId: "team-1", role: "lead" });
    expect(setMembership(on, "ws-1", "pane-1", { roleId: null, teamId: "team-1", role: "lead" })).toBe(on);
  });

  it("neither finds nor makes a team: an id names whatever the workspace holds, or nothing", () => {
    // The one thing the primitive does not do. A name-keyed write used to
    // mint a roster-only team here; whether the id names a team is
    // `joinTeam`'s question, asked before this is reached.
    const start = base();
    const next = setMembership(start, "ws-1", "pane-1", { roleId: null, teamId: "team-9", role: "lead" });
    expect(next[0].teams).toBe(start[0].teams);
    expect(next[0].panes[0].team).toEqual({ roleId: null, teamId: "team-9", role: "lead" });
  });
});

describe("mapWorkspaceTeams", () => {
  it("adds and drops, leaving the key off a workspace with no teams", () => {
    const base = [workspace("ws-1", [])];
    const team: Team = { id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } };
    const added = mapWorkspaceTeams(base, "ws-1", (teams) => [...teams, team]);
    expect(added[0].teams).toEqual([team]);
    // The same teams back is the same workspace back.
    expect(mapWorkspaceTeams(added, "ws-1", (teams) => teams)[0]).toBe(added[0]);
    const emptied = mapWorkspaceTeams(added, "ws-1", () => []);
    expect("teams" in emptied[0]).toBe(false);
  });

  it("resolves a pane to its team, and calls a dangling id the broken deck it is", () => {
    const ws = workspace("ws-1", [{ ...pane("pane-1"), team: { roleId: null, teamId: "team-1", role: "lead" } }], {
      teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } }],
    });
    expect(teamOfPane(ws, ws.panes[0])).toEqual({ id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } });
    expect(findTeamByName(ws, "API")?.id).toBe("team-1");
    // The reader sets such a deck aside and no transition writes one, so a
    // miss is never read as "on no team".
    const dangling = { ...ws.panes[0], team: { roleId: null, teamId: "team-9", role: "lead" } };
    expect(() => teamOfPane(ws, dangling)).toThrow("team-9");
  });
});
