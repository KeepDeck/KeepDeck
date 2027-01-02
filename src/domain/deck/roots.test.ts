import { describe, expect, it } from "vitest";
import { createProjectInstance } from "../projectInstance";
import type { Project } from "./projects";
import type { Pane } from "./panes";
import type { Team } from "./teams";
import {
  skillRootsOf,
  projectDirectories,
} from "./roots";

const project = (over: Partial<Project>): Project => ({
  id: "ws-1",
  instance: createProjectInstance(),
  name: "web",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  panes: [],
  ...over,
});

/** A team attached to `cwd` and its one member: the directory is the
 * team's, and the pane runs in it. */
const teamed = (id: string, cwd: string): { team: Team; pane: Pane } => ({
  team: { id: `team-${id}`, name: id, location: { kind: "attached", cwd } },
  pane: { id, agentType: "claude", team: { roleId: null, teamId: `team-${id}`, role: "lead" } },
});
/** A project whose teams hold the given directories, one member each. */
const holding = (over: Partial<Project>, dirs: [string, string][]): Project => {
  const members = dirs.map(([id, cwd]) => teamed(id, cwd));
  return project({
    ...over,
    teams: members.map((entry) => entry.team),
    panes: members.map((entry) => entry.pane),
  });
};

describe("projectDirectories", () => {
  it("a shared base root brings no foreign folder in", () => {
    // Three projects plant worktrees under ONE base — the base is only a
    // suggestion of where worktrees may land, never a folder source: each
    // project's set holds its own folders and its own teams' folders, and
    // none of the siblings'.
    const base = "/wt";
    const a = holding(
      { id: "a", folders: [{ id: "root", path: "/repo/a" }], worktreeBaseDir: base },
      [["p1", `${base}/kd-a-1`], ["p2", `${base}/kd-a-2`]],
    );
    const b = holding({ id: "b", folders: [{ id: "root", path: "/repo/b" }], worktreeBaseDir: base }, [["p3", `${base}/kd-b-1`]]);
    const c = project({ id: "c", folders: [{ id: "root", path: "/repo/c" }], worktreeBaseDir: base, panes: [] });

    const setA = projectDirectories(a);
    expect([...setA].sort()).toEqual(["/repo/a", "/wt/kd-a-1", "/wt/kd-a-2"]);
    expect(setA.has("/wt/kd-b-1")).toBe(false);
    expect(setA.has("/repo/b")).toBe(false);
    expect(projectDirectories(b).has("/wt/kd-a-1")).toBe(false);
    expect([...projectDirectories(c)].sort()).toEqual(["/repo/c"]);
    // The base root itself is nobody's folder unless a team runs in it.
    for (const set of [setA, projectDirectories(b)]) {
      expect(set.has(base)).toBe(false);
    }
  });

  it("a team with nobody on it contributes nothing — no pane runs there", () => {
    // The set is where panes RUN. A team that kept its directory after its
    // last member closed holds a folder no process is in, and a scope
    // built on this set must not reach it.
    const set = projectDirectories(
      project({
        teams: [{ id: "team-empty", name: "empty", location: { kind: "attached", cwd: "/wt/empty" } }],
        panes: [],
      }),
    );
    expect([...set]).toEqual(["/repo"]);
  });

  it("a pane whose team has no resolved cwd contributes nothing yet", () => {
    // A team still creating its directory has no honest process location —
    // falling back to a project folder would describe the wrong folder.
    const set = projectDirectories(
      project({
        teams: [
          {
            id: "team-1",
            name: "making",
            location: { kind: "provisioning", intent: { repo: "/repo", path: "/wt/a", index: 1 } },
          },
        ],
        panes: [{ id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }],
      }),
    );
    expect([...set]).toEqual(["/repo"]);
  });
});

describe("skillRootsOf", () => {
  it("names every directory a CLI starts in, once each, and none for a create in flight", () => {
    // The root team's agent and a remote pane start in the project folder; a
    // team's members in its worktree, once between them; a member of a
    // team mid-create nowhere yet. Through the one formula, so the four
    // answers cannot drift from the sweep's and the plan's.
    const roots = skillRootsOf(
      project({
        teams: [
          { id: "team-r", name: "root", location: { kind: "attached", cwd: "/repo" } },
          { id: "team-a", name: "a", location: { kind: "attached", cwd: "/wt/a" } },
          {
            id: "team-b",
            name: "b",
            location: { kind: "provisioning", intent: { repo: "/repo", path: "/wt/b", index: 5 } },
          },
        ],
        panes: [
          { id: "bare", agentType: "claude", team: { roleId: null, teamId: "team-r", role: "lead" } },
          { id: "remote", agentType: "claude", team: { roleId: null, teamId: "team-r", role: "impl-1" }, location: { kind: "remote", endpoint: "ws://vps" } },
          { id: "wt", agentType: "claude", team: { roleId: null, teamId: "team-a", role: "lead" } },
          { id: "wt-again", agentType: "claude", team: { roleId: null, teamId: "team-a", role: "impl-1" } },
          { id: "pending", agentType: "claude", team: { roleId: null, teamId: "team-b", role: "lead" } },
        ],
      }),
    );
    expect(roots).toEqual(["/repo", "/wt/a"]);
  });
});
