import { describe, expect, it } from "vitest";
import { createProjectInstance } from "../projectInstance";
import { paneBlock, paneHasProcess, suspensionWriteBlock, type Pane } from "./panes";
import {
  paneBranch,
  paneExecutionCwd,
  panePlacement,
  paneProvisioning,
  paneWorktree,
  skillRootsOf,
} from "./roots";
import type { Team } from "./teams";
import type { Project } from "./projects";

const makeProject = (over: Partial<Project> = {}): Project => ({
  id: "ws-1",
  instance: createProjectInstance(),
  name: "web",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: "/wt",
  panes: [],
  ...over,
});

const owner: Team = {
  id: "team-1",
  name: "api",
  location: { kind: "attached", cwd: "/wt/team", branch: "kd/team" },
};
const creating: Team = {
  id: "team-2",
  name: "web",
  location: { kind: "provisioning", intent: { repo: "/repo", path: "/wt/pending", index: 2 } },
};
const onRoot: Team = {
  id: "team-4",
  name: "root",
  location: { kind: "attached", cwd: "/repo", branch: "main" },
};

const member = (teamId: string, own?: Pane["location"]): Pane => ({
  id: `pane-${teamId}`,
  agentType: "claude",
  team: { roleId: null, teamId, role: "lead" },
  ...(own && { location: own }),
});

describe("pane placement before migration", () => {
  it("a member runs in its team's directory — a remote endpoint of its own changes nothing", () => {
    const project = makeProject({ teams: [owner] });
    expect(panePlacement(project, member("team-1"))).toEqual(owner.location);
    expect(paneExecutionCwd(project, member("team-1"))).toBe("/wt/team");
    expect(
      paneExecutionCwd(project, member("team-1", { kind: "remote", endpoint: "ws://vps" })),
    ).toBe("/wt/team");
    expect(paneBranch(project, member("team-1"))).toBe("kd/team");
  });

  it("a member of a team still creating its directory runs nowhere yet", () => {
    const project = makeProject({ teams: [creating] });
    expect(paneExecutionCwd(project, member("team-2"))).toBeNull();
    expect(paneBranch(project, member("team-2"))).toBeUndefined();
    expect(paneWorktree(project, member("team-2"))).toBeNull();
    // Skills staging arms no directory for it either.
    expect(skillRootsOf(makeProject({ teams: [creating], panes: [member("team-2")] }))).toEqual([]);
  });


  it("paneWorktree names a team's directory apart from the project's folders, and nothing for any of them", () => {
    const project = makeProject({ teams: [owner, onRoot] });
    expect(paneWorktree(project, member("team-1"))).toEqual({ cwd: "/wt/team", branch: "kd/team" });
    // A folder's team runs in it: a branch, but no worktree of its own,
    // wherever that folder stands in the list.
    expect(paneBranch(project, member("team-4"))).toBe("main");
    expect(paneWorktree(project, member("team-4"))).toBeNull();
    expect(paneWorktree(makeProject({ folders: [{ id: "other", path: "/other" }, { id: "root", path: "/repo/" }], teams: [onRoot] }), member("team-4"))).toBeNull();
  });
});

describe("every placement question reads the team", () => {
  it("a member of a team whose create is in flight has no process, cannot be suspended, and wears the card", () => {
    // The pane's own record says nothing about a create; its team's does.
    // Every surface that asks "is this pane still being created" must get
    // the same answer from the same reading.
    const project = makeProject({ teams: [creating] });
    const pane = member("team-2");
    expect(paneProvisioning(project, pane)).toEqual(creating.location);
    expect(paneHasProcess(project, pane)).toBe(false);
    expect(suspensionWriteBlock(project, pane)).toBe("provisioning");
    expect(paneBlock(project, pane, true)).toEqual({ kind: "provisioning", failed: false });
    // The same pane on a team that owns its directory is an ordinary pane.
    const landed = makeProject({ teams: [owner] });
    expect(paneProvisioning(landed, member("team-1"))).toBeNull();
    expect(paneHasProcess(landed, member("team-1"))).toBe(true);
    expect(suspensionWriteBlock(landed, member("team-1"))).toBeNull();
  });

  it("a remote member is refused a suspend by name, whatever its team is doing", () => {
    const remote = member("team-1", { kind: "remote", endpoint: "ws://vps" });
    expect(suspensionWriteBlock(makeProject({ teams: [owner] }), remote)).toBe("remote");
    expect(suspensionWriteBlock(makeProject({ teams: [creating] }), { ...remote, team: { roleId: null, teamId: "team-2", role: "lead" } })).toBe("remote");
  });
});
