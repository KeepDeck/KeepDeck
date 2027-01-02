import { describe, expect, it, vi } from "vitest";
import type { Project } from "../domain/deck";
import { createProjectInstance } from "../domain/projectInstance";
import { teamBirth } from "./teamBirth";

const project = (id: string, name: string, teams: { id: string; name: string; cwd: string }[]): Project => ({
  id,
  instance: createProjectInstance(),
  name,
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: "/wt",
  panes: [],
  teams: teams.map((team) => ({ id: team.id, name: team.name, location: { kind: "attached", cwd: team.cwd } })),
});

const here = project("ws-1", "web", [{ id: "team-1", name: "api", cwd: "/wt/api" }]);

describe("teamBirth", () => {
  it("stops at a name a team here answers to, before the machine is asked anything", async () => {
    const preview = vi.fn();
    expect(await teamBirth(here, " api ", { kind: "main", folderId: "root" }, preview)).toEqual({ kind: "taken", name: "api" });
    expect(preview).not.toHaveBeenCalled();
  });
});
