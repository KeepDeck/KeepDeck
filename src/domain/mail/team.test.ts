import { describe, expect, it } from "vitest";
import type { Pane, Project } from "../deck";
import { resolveNamedPanes, type NamedPane } from "../deck/teams/testSupport";
import { createProjectInstance } from "../projectInstance";
import { teamNameKey, teamOf } from "./team";
import { present } from "@keepdeck/plugin-api/testing";

/** Membership spoken by name, the way a fixture says it; `project`
 * resolves it into the team the pane then holds by id — the root team for
 * a pane that names none. */
const pane = (id: string, named?: { name: string; role: string }): NamedPane => ({
  id,
  agentType: "claude",
  ...(named ? { named } : {}),
});

const makeProject = (panes: NamedPane[]): Project =>
  resolveNamedPanes({
    id: "ws-1",
    instance: createProjectInstance(),
    name: "web",
    folders: [{ id: "root", path: "/repo" }],
    worktreeBaseDir: null,
    panes,
  });

/** The pane as the project holds it — the fixture's object is resolved
 * into a new one, so a test reads it back by id. */
const held = (project: Project, id: string): Pane => present(project.panes.find((p) => p.id === id), `the ${id} pane`);

describe("teamNameKey", () => {
  it("folds case and surrounding space, and nothing else", () => {
    expect(teamNameKey(" API ")).toBe("api");
    expect(teamNameKey("api")).toBe("api");
    expect(teamNameKey("Api Team")).toBe("api team");
  });
});

describe("teamOf", () => {
  it("names the team the pane is on — the project's root team like any other", () => {
    const project = makeProject([pane("pane-1"), pane("pane-2", { name: "api", role: "lead" })]);
    expect(teamOf(project, held(project, "pane-1"))).toEqual({ id: "root-ws-1", name: "web", role: "pane-1" });
    // The id is what a caller hands back to `team.add`; the name is what it
    // says out loud.
    expect(teamOf(project, held(project, "pane-2"))).toEqual({
      id: expect.stringMatching(/^team-\d+$/),
      name: "api",
      role: "lead",
    });
  });

  it("reads the NAME off the team, not off the pane", () => {
    // The pane holds an id; a rename reaches it through the team.
    const project = makeProject([pane("pane-1", { name: "api", role: "lead" })]);
    const renamed = { ...project, teams: (project.teams ?? []).map((team) => ({ ...team, name: "platform" })) };
    expect(teamOf(renamed, held(renamed, "pane-1")).name).toBe("platform");
  });
});
