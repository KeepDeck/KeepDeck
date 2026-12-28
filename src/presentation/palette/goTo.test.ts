import { expect, it } from "vitest";
import { teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import { heldAt } from "../tasks/published.test-support";
import { navigationRows } from "./goTo";
import { start } from "./session";

it("offers the running filter for a hidden role on a live team only when no visible result matches", () => {
  const workspace = teamedWorkspace("tools", ["lead", "writer", "task-2"]);
  const search = (text: string, board = false) => navigationRows({
    frame: start("Go to", text).current,
    workspace,
    facts: {
      workspaces: [workspace], activeId: workspace.id, openTeamId: "team-1", recentTeams: [],
      teamFilter: { "team-1": ["lead"] }, markOf: (id) => id === "lead" ? "working" : "stopped",
    },
    board: board ? heldAt(4, 27).board : null,
    life: 4, startAt: 0, recent: [], answer: null,
  }, 0).sections.flatMap(({ items }) => items.map(({ pick }) => pick.kind));

  expect(search("writer team-1 tools")).toEqual(["toggle"]);
  expect(search("цкшеук")).toEqual(["toggle"]);
  expect(search("unknown")).toEqual([]);
  expect(search("task-2")).toEqual(["toggle"]);
  expect(search("task-2", true)).toEqual(["open"]);
});
