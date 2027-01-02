import { describe, expect, it, vi } from "vitest";
import type { Project } from "../domain/deck";
import { createProjectInstance } from "../domain/projectInstance";
import { createPluginProjectDirs } from "./pluginProjectDirs";

const project = (id: string): Project => ({
  id,
  instance: createProjectInstance(),
  name: id,
  folders: [{ id: "root", path: `/${id}` }],
  worktreeBaseDir: null,
  panes: [],
});
const refOf = (project: Project) => ({ id: project.id, instance: project.instance });

function setup(projects: Project[]) {
  const deps = {
    projects: () => projects,
    create: vi.fn(async (pluginId: string, projectId: string) => `/home/plugin-workspaces/${pluginId}/${projectId}`),
  };
  return { deps, dirs: createPluginProjectDirs(deps) };
}

describe("createPluginProjectDirs", () => {
  it("hands a plugin its directory for a live project, made natively under its own id", async () => {
    const one = project("ws-1");
    const { deps, dirs } = setup([one]);
    expect(await dirs.forPlugin("keepdeck.claude").dir(refOf(one))).toBe("/home/plugin-workspaces/keepdeck.claude/ws-1");
    expect(deps.create).toHaveBeenCalledWith("keepdeck.claude", "ws-1");
  });

  it("refuses a project the deck does not hold under that lifetime", async () => {
    const one = project("ws-1");
    const { deps, dirs } = setup([one]);
    const stale = { id: "ws-1", instance: "an-earlier-life" };
    await expect(dirs.forPlugin("p").dir(stale)).rejects.toThrow('project "ws-1" is gone');
    await expect(dirs.forPlugin("p").dir({ id: "ws-9", instance: "x" })).rejects.toThrow("gone");
    expect(deps.create).not.toHaveBeenCalled();
  });
});
