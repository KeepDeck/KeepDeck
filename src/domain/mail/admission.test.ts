import { describe, expect, it } from "vitest";
import type { Pane, Workspace } from "../deck";
import { createWorkspaceInstance } from "../workspaceInstance";
import { seatsOnTeam } from "./admission";

const on = (id: string, teamId: string, role: string): Pane => ({ id, agentType: "claude", team: { roleId: null, teamId, role } });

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
// it is the team's seats, as the deck holds them.
describe("seatsOnTeam", () => {
  const seat = (address: string) => ({ address, roleId: null });

  it("is the seats the team's members hold, in deck order, and no other team's", () => {
    const ws = workspace([on("p1", "team-1", "lead"), on("p2", "team-2", "lead"), on("p3", "team-1", "impl-1")]);
    expect(seatsOnTeam(ws, "team-1")).toEqual([seat("lead"), seat("impl-1")]);
  });

  it("leaves out the pane moving onto the team, which holds no seat there yet", () => {
    const ws = workspace([on("p1", "team-1", "lead"), on("p3", "team-1", "impl-1")]);
    expect(seatsOnTeam(ws, "team-1", "p1")).toEqual([seat("impl-1")]);
  });
});
