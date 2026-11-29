import { describe, expect, it } from "vitest";
import type { Pane, Workspace } from "../deck";
import { createWorkspaceInstance } from "../workspaceInstance";
import { rolesOnTeam } from "./admission";

const on = (id: string, teamId: string, role: string): Pane => ({ id, agentType: "claude", team: { teamId, role } });

const workspace = (panes: Pane[]): Workspace => ({
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "ws",
  cwd: "/repo",
  worktreeBaseDir: null,
  panes,
  teams: [
    { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo" } },
    { id: "team-2", name: "web", location: { kind: "attached", cwd: "/repo/web" } },
  ],
});

// Who may join a team is the role catalog's, in Rust; what the page hands
// it is the team's addresses, as the deck holds them.
describe("rolesOnTeam", () => {
  it("is the addresses the team's members hold, in deck order, and no other team's", () => {
    const ws = workspace([on("p1", "team-1", "lead"), on("p2", "team-2", "lead"), on("p3", "team-1", "impl-1")]);
    expect(rolesOnTeam(ws, "team-1")).toEqual(["lead", "impl-1"]);
  });

  it("leaves out the pane moving onto the team, which holds no address there yet", () => {
    const ws = workspace([on("p1", "team-1", "lead"), on("p3", "team-1", "impl-1")]);
    expect(rolesOnTeam(ws, "team-1", "p1")).toEqual(["impl-1"]);
  });
});
