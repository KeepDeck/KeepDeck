import { describe, expect, it } from "vitest";
import type { Workspace } from "../domain/deck";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { usagePlace } from "./usagePlace";

const ws: Workspace = {
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "Deck",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  teams: [
    { id: "team-1", name: "x", location: { kind: "attached", cwd: "/repo/wt", branch: "kd/x" } },
    { id: "team-2", name: "y", location: { kind: "attached", cwd: "/repo/wt2" } },
    { id: "team-r", name: "deck", location: { kind: "attached", cwd: "/repo" } },
  ],
  panes: [
    { id: "p1", agentType: "claude", name: "Named", autoTitle: "ignored", team: { roleId: null, teamId: "team-1", role: "lead" } },
    { id: "p2", agentType: "codex", autoTitle: "⠋ vitest --watch", team: { roleId: null, teamId: "team-2", role: "lead" } },
    { id: "p3", agentType: "kimi", team: { roleId: null, teamId: "team-r", role: "lead" } },
  ],
};

const pane = (id: string) => {
  const found = ws.panes.find((candidate) => candidate.id === id);
  if (!found) throw new Error(`no pane ${id}`);
  return found;
};

const AGENTS = [{ id: "codex", label: "Codex", titleGlyphs: ["⠋"] }];
const placeOf = (id: string) => usagePlace(ws, pane(id), AGENTS);

describe("usagePlace", () => {
  it("names the pane by the user's name, else by its own title without its agent's decoration, else not at all", () => {
    expect(placeOf("p1").paneName).toBe("Named");
    expect(placeOf("p2").paneName).toBe("vitest --watch");
    // Its place in the workspace says nothing once it is gone.
    expect(placeOf("p3").paneName).toBe("");
  });

  it("carries the workspace, and the worktree the pane works in with its branch when it has one", () => {
    expect(placeOf("p1")).toEqual({
      workspaceId: "ws-1",
      workspaceName: "Deck",
      workspaceCwd: "/repo",
      paneId: "p1",
      paneName: "Named",
      worktree: { path: "/repo/wt", repo: "/repo", branch: "kd/x" },
      team: { kind: "member", id: "team-1", name: "x", role: "lead" },
    });
    expect(placeOf("p2").worktree).toEqual({ path: "/repo/wt2", repo: "/repo" });
    // A pane in the workspace's own directory works in no worktree.
    expect(placeOf("p3")).not.toHaveProperty("worktree");
  });

  it("remembers the team by its name at the time and the pane's role — the root team like any other", () => {
    expect(placeOf("p2").team).toEqual({ kind: "member", id: "team-2", name: "y", role: "lead" });
    expect(placeOf("p3").team).toEqual({ kind: "member", id: "team-r", name: "deck", role: "lead" });
  });
});
