import { describe, expect, it } from "vitest";
import type { Workspace } from "../deck";
import { resolveNamedPanes, type NamedPane } from "../deck/teams/testSupport";
import { createWorkspaceInstance } from "../workspaceInstance";
import { teamNamesIn } from "./teamPlan";

/** Membership spoken by name, the way the dialog says it; `workspace`
 * resolves it into the team the pane then holds by id. */
const pane = (id: string, named?: { name: string; role: string }): NamedPane => ({
  id,
  agentType: "claude",
  ...(named ? { named } : {}),
});

const workspace = (panes: NamedPane[]): Workspace =>
  resolveNamedPanes({
    id: "ws-1",
    instance: createWorkspaceInstance(),
    name: "web",
    folders: [{ id: "root", path: "/repo" }],
    worktreeBaseDir: null,
    panes,
  });

describe("teamNamesIn", () => {
  it("names every team the workspace runs, in pane order", () => {
    // A workspace holds as many as it is given. Nothing in the model ever
    // said one — roles are unique per TEAM, so `lead@api` and `lead@web` are
    // two members of two teams and always were.
    const ws = workspace([
      pane("pane-1", { name: "api", role: "lead" }),
      pane("pane-2", { name: "web", role: "lead" }),
      pane("pane-3", { name: "api", role: "impl-1" }),
      pane("pane-4"),
    ]);
    expect(teamNamesIn(ws)).toEqual(["api", "web"]);
  });

  it("counts a name once however it was cased, keeping the first spelling", () => {
    // The same comparison the roles use — somebody typing "API" means the
    // team they called "api" — and what comes back is what they will read.
    const ws = workspace([
      pane("pane-1", { name: "api", role: "lead" }),
      pane("pane-2", { name: "API", role: "impl-1" }),
    ]);
    expect(teamNamesIn(ws)).toEqual(["api"]);
  });

  it("counts a name once however it was padded — a document's \" API \" is the same team", () => {
    const ws = workspace([
      pane("pane-1", { name: "api", role: "lead" }),
      pane("pane-2", { name: " API ", role: "impl-1" }),
    ]);
    expect(teamNamesIn(ws)).toEqual(["api"]);
  });

  it("answers with nothing for a workspace running none", () => {
    expect(teamNamesIn(workspace([]))).toEqual([]);
  });
});
