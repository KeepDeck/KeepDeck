import { describe, expect, it } from "vitest";
import { initialDeckState, type Project } from "../domain/deck";
import { createProjectInstance } from "../domain/projectInstance";
import { createDeckStore } from "./deckStore";
import { placeOf, toProjectPlaces, toProjectSnapshot } from "./pluginSnapshots";

const baseProject: Project = {
  id: "w1",
  instance: createProjectInstance(),
  name: "Deck",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  teams: [
    { id: "team-1", name: "x", location: { kind: "attached", cwd: "/repo/wt", branch: "kd/x" } },
    // Nobody on it: still a team, still a directory — a plugin sees the fact.
    { id: "team-2", name: "empty", location: { kind: "attached", cwd: "/repo/wt2", branch: "kd/y" } },
    // Being created: no directory yet, the branch it is heading for.
    {
      id: "team-3",
      name: "making",
      location: { kind: "provisioning", intent: { repo: "/repo", path: "/repo/wt3", branch: "kd/z", index: 3 } },
    },
    // A team in the project's folder itself: no worktree of its own.
    { id: "team-r", name: "deck", location: { kind: "attached", cwd: "/repo" } },
  ],
  panes: [
    { id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
    { id: "p2", agentType: "codex", team: { roleId: null, teamId: "team-r", role: "lead" }, autoTitle: "vitest --watch" },
    {
      id: "p3", agentType: "kimi", team: { roleId: null, teamId: "team-r", role: "impl-1" },
      name: "Named", autoTitle: "ignored", start: { kind: "fixed", cwd: "/repo" },
    },
  ],
};

describe("toProjectSnapshot", () => {
  it("projects identity and location, drops runtime-only concerns", () => {
    expect(toProjectSnapshot(baseProject)).toEqual({
      id: "w1",
      instance: baseProject.instance,
      name: "Deck",
      cwd: "/repo",
      panes: [
        { id: "p1", name: "p1", cwd: "/repo/wt", branch: "kd/x", agentType: "claude", team: "team-1", role: "lead" },
        { id: "p2", name: "vitest --watch", agentType: "codex", team: "team-r", role: "lead" },
        { id: "p3", name: "Named", agentType: "kimi", team: "team-r", role: "impl-1" },
      ],
      teams: [
        { id: "team-1", name: "x", cwd: "/repo/wt", branch: "kd/x" },
        { id: "team-2", name: "empty", cwd: "/repo/wt2", branch: "kd/y" },
        { id: "team-3", name: "making", branch: "kd/z" },
        { id: "team-r", name: "deck", cwd: "/repo" },
      ],
    });
  });

  it("keeps saved pane starts distinct after teams switch targets and an unused folder is removed", () => {
    const firstFolder = { id: "kernel", path: "/repo" };
    const project: Project = {
      ...baseProject,
      folders: [firstFolder, { id: "other", path: "/other" }],
      teams: [
        { id: "team-1", name: "x", location: { kind: "attached", cwd: "/repo/wt", branch: "kd/x" } },
        { id: "team-r", name: "deck", location: { kind: "attached", cwd: "/repo" } },
      ],
      panes: [
        { ...baseProject.panes[0], start: { kind: "fixed", cwd: "/repo", branch: "main" } },
        {
          ...baseProject.panes[2], id: "new",
          team: { ...baseProject.panes[2].team, teamId: "team-1" },
          start: { kind: "fixed", cwd: "/repo/wt", branch: "kd/x" },
        },
        // team-r returned to /repo. Its old lead stayed in its linked worktree.
        { ...baseProject.panes[1], start: { kind: "fixed", cwd: "/repo/old", branch: "kd/old" } },
        { ...baseProject.panes[0], id: "pending", team: { ...baseProject.panes[0].team, role: "impl-2" }, start: { kind: "pending" } },
        {
          ...baseProject.panes[1], id: "unresolved",
          team: { ...baseProject.panes[1].team, role: "impl-2" },
          start: { kind: "unresolved", original: { agent: "codex", sessionId: "old-session", cwd: "/unverified" } },
        },
        baseProject.panes[2],
      ],
    };
    const snapshot = toProjectSnapshot(project);

    // Of several folders none stands for the project.
    expect(snapshot).not.toHaveProperty("cwd");
    expect(snapshot.teams).toEqual([
      { id: "team-1", name: "x", cwd: "/repo/wt", branch: "kd/x" },
      { id: "team-r", name: "deck", cwd: "/repo" },
    ]);
    expect(snapshot.panes.map(({ name: _name, agentType: _agentType, ...location }) => location)).toStrictEqual([
      { id: "p1", team: "team-1", role: "lead", cwd: "/repo", branch: "main" },
      { id: "new", team: "team-1", role: "impl-1", cwd: "/repo/wt", branch: "kd/x" },
      { id: "p2", team: "team-r", role: "lead", cwd: "/repo/old", branch: "kd/old" },
      { id: "pending", team: "team-1", role: "impl-2" },
      { id: "unresolved", team: "team-r", role: "impl-2" },
      { id: "p3", team: "team-r", role: "impl-1", cwd: "/repo" },
    ]);
    expect(toProjectSnapshot({ ...project, folders: [firstFolder] })).toStrictEqual({ ...snapshot, cwd: "/repo" });
  });

  it("pane name precedence is manual name, then auto title, then id", () => {
    const [p1, p2, p3] = toProjectSnapshot(baseProject).panes;
    expect(p1.name).toBe("p1");
    expect(p2.name).toBe("vitest --watch");
    expect(p3.name).toBe("Named");
  });
});

describe("toProjectPlaces", () => {
  const project: Project = {
    ...baseProject,
    folders: [{ id: "a", path: "/repo" }, { id: "b", path: "/b" }],
    teams: baseProject.teams?.filter(({ id }) => id !== "team-2"),
    panes: [...baseProject.panes, { ...baseProject.panes[1], id: "pane-9", start: { kind: "fixed", cwd: "/old", branch: "kd/old" } }],
  };
  const placesOf = (folders: Project["folders"]) => {
    const deck = createDeckStore({ ...initialDeckState, projects: [project] });
    const next = { ...project, folders };
    deck.dispatch({ type: "hydrate", state: { ...deck.getSnapshot(), projects: [next] } });
    return toProjectPlaces(next, deck.projectRoots().get(baseProject.id));
  };

  it("offers each directory once by its own attachment, whatever the order of folders", () => {
    const places = placesOf(project.folders);
    expect(places.map(({ cwd, branch }) => [cwd, branch])).toEqual([["/repo/wt", "kd/x"], ["/old", "kd/old"], ["/repo", undefined], ["/b", undefined]]);
    expect(places.map(({ id }) => placeOf(id))).toMatchObject([
      { at: { kind: "team", id: "team-1" } }, { at: { kind: "pane", id: "pane-9" } },
      { instance: baseProject.instance, at: { kind: "folder", id: "a" } }, { at: { kind: "folder", id: "b" } },
    ]);
    const ids = (list: typeof places) => new Map(list.map(({ cwd, id }) => [cwd, id]));
    expect(ids(placesOf([...project.folders].reverse()))).toEqual(ids(places));
  });
});
