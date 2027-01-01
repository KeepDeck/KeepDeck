import { describe, expect, it, vi } from "vitest";
import type { Workspace } from "../domain/deck";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { teamBirth } from "./teamBirth";

const ws = (id: string, name: string, teams: { id: string; name: string; cwd: string }[]): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name,
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: "/wt",
  panes: [],
  teams: teams.map((team) => ({ id: team.id, name: team.name, location: { kind: "attached", cwd: team.cwd } })),
});

const here = ws("ws-1", "web", [{ id: "team-1", name: "api", cwd: "/wt/api" }]);

describe("teamBirth", () => {
  it("stops at a name a team here answers to, before the machine is asked anything", async () => {
    const preview = vi.fn();
    expect(await teamBirth(here, " api ", { kind: "main", folderId: "root" }, preview)).toEqual({ kind: "taken", name: "api" });
    expect(preview).not.toHaveBeenCalled();
  });
});
