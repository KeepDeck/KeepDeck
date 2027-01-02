import { describe, expect, it } from "vitest";
import type { Project } from "../deck/projects";
import { createProjectInstance } from "../projectInstance";
import { deckFactsOf } from "./facts";

const project = (over: Partial<Project> = {}): Project => ({
  id: "ws-a",
  instance: createProjectInstance(),
  name: "web",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: "/wt",
  panes: [],
  ...over,
});

describe("deckFactsOf", () => {
  it("hands every team where it runs — attached, or still being made", () => {
    const facts = deckFactsOf([
      project({
        teams: [
          { id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/a", branch: "kd/web/1" } },
          { id: "team-2", name: "root", location: { kind: "attached", cwd: "/repo" } },
          { id: "team-3", name: "new", location: { kind: "provisioning", intent: { repo: "/original", path: "/wt/b", branch: "kd/web/2", base: "main", index: 2 } } },
        ],
      }),
    ]);
    expect(facts.projects[0].teams).toEqual([
      { id: "team-1", at: { kind: "attached", cwd: "/wt/a", branch: "kd/web/1" } },
      { id: "team-2", at: { kind: "attached", cwd: "/repo", branch: null } },
      { id: "team-3", at: { kind: "provisioning", repo: "/original", path: "/wt/b", branch: "kd/web/2", base: "main" } },
    ]);
  });

  it("hands every pane with its team, whether it is remote, and whether it was suspended", () => {
    const seat = (role: string) => ({ teamId: "team-r", role, roleId: null });
    const facts = deckFactsOf([
      project({
        teams: [
          { id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/a" } },
          { id: "team-r", name: "web", location: { kind: "attached", cwd: "/repo" } },
        ],
        panes: [
          { id: "pane-1", agentType: "a", team: { roleId: null, teamId: "team-1", role: "lead" } },
          { id: "pane-2", agentType: "a", team: seat("lead"), start: { kind: "fixed", cwd: "/old" }, location: { kind: "remote", endpoint: "ws://vps" } },
          { id: "pane-3", agentType: "a", team: seat("impl-1"), idle: { reason: "suspended", at: "t" } },
          { id: "pane-4", agentType: "a", team: seat("impl-2"), idle: { reason: "parked" } },
        ],
      }),
    ]);
    expect(facts.projects[0].panes).toEqual([
      { id: "pane-1", team: "team-1", remote: false, suspended: false },
      { id: "pane-2", team: "team-r", start: "/old", remote: true, suspended: false },
      { id: "pane-3", team: "team-r", remote: false, suspended: true },
      { id: "pane-4", team: "team-r", remote: false, suspended: false },
    ]);
  });

  it("tells an archived project from one whose archive was under way, and both from a live one", () => {
    const facts = deckFactsOf([
      project({ id: "ws-live" }),
      project({ id: "ws-done", archived: { at: "t", phase: "archived" } }),
      project({ id: "ws-mid", archived: { at: "t", phase: "archiving" } }),
    ]);
    expect(facts.projects.map(({ id, archived, archiving }) => ({ id, archived, archiving }))).toEqual([
      { id: "ws-live", archived: false, archiving: false },
      { id: "ws-done", archived: true, archiving: false },
      { id: "ws-mid", archived: false, archiving: true },
    ]);
    expect(facts.projects[0]).toMatchObject({ name: "web", worktreeBase: "/wt" });
    expect(facts.projects[0].folders).toEqual([{ id: "root", path: "/repo" }]);
  });
});
