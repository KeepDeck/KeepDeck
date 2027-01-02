import { describe, expect, it } from "vitest";
import type { Project } from "../deck";
import { resolveNamedPanes, type NamedPane } from "../deck/teams/testSupport";
import { createProjectInstance } from "../projectInstance";
import { teamNamesIn } from "./teamPlan";

/** Membership spoken by name, the way the dialog says it; `project`
 * resolves it into the team the pane then holds by id. */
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

describe("teamNamesIn", () => {
  it("names every team the project runs, in pane order", () => {
    // A project holds as many as it is given. Nothing in the model ever
    // said one — roles are unique per TEAM, so `lead@api` and `lead@web` are
    // two members of two teams and always were.
    const project = makeProject([
      pane("pane-1", { name: "api", role: "lead" }),
      pane("pane-2", { name: "web", role: "lead" }),
      pane("pane-3", { name: "api", role: "impl-1" }),
      pane("pane-4"),
    ]);
    expect(teamNamesIn(project)).toEqual(["api", "web"]);
  });

  it("counts a name once however it was cased, keeping the first spelling", () => {
    // The same comparison the roles use — somebody typing "API" means the
    // team they called "api" — and what comes back is what they will read.
    const project = makeProject([
      pane("pane-1", { name: "api", role: "lead" }),
      pane("pane-2", { name: "API", role: "impl-1" }),
    ]);
    expect(teamNamesIn(project)).toEqual(["api"]);
  });

  it("counts a name once however it was padded — a document's \" API \" is the same team", () => {
    const project = makeProject([
      pane("pane-1", { name: "api", role: "lead" }),
      pane("pane-2", { name: " API ", role: "impl-1" }),
    ]);
    expect(teamNamesIn(project)).toEqual(["api"]);
  });

  it("answers with nothing for a project running none", () => {
    expect(teamNamesIn(makeProject([]))).toEqual([]);
  });
});
