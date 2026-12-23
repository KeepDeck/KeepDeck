import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { taskByKey } from "./boardView";
import { groupHostsOf, listItemKey, listRowClassName, listViewOf, stepRow, type ListItem } from "./listView";
import { openRowOf, withOpenRow } from "./openRow";
import { LAST_LIFE, teamAt } from "./published.test-support";
import { NOT_NARROWED, type Narrowing } from "./queryView";
import type { DragState } from "./rowDrag";
import type { ShownTeam } from "./teamOnScreen";

const API: readonly ShownTeam[] = [{ id: "team-1", name: "api" }];
const { board, tasks } = teamAt(LAST_LIFE.life, LAST_LIFE.version);

/** The list by status with the open task `id` in it, as the dialog makes it. */
function listWith(id: string, { folded = [] as string[], query = NOT_NARROWED as Narrowing, shown = API } = {}): ListItem[] {
  const task = present(taskByKey(board, id), id);
  const shut = new Set(folded);
  return withOpenRow(listViewOf(tasks, board, shown, 0, query, shut, id), openRowOf(task, board, shown, 0, query, false), groupHostsOf(task, shut));
}
const rowOf = (items: readonly ListItem[], id: string) => {
  const row = items.find((item) => item.key === id);
  if (row?.kind !== "row") throw new Error(`expected the row ${id}`);
  return row;
};

describe("the open task's row", () => {
  it("is left where its own place is drawn, with nothing to say", () => {
    const items = listWith("task-2");
    expect(items.filter((item) => item.key === "task-2")).toHaveLength(1);
    expect(rowOf(items, "task-2")).toMatchObject({ mark: null, status: "todo", open: true });
  });

  it("stands right under the folded heading of its group, once, said to be the open one", () => {
    const items = listWith("task-2", { folded: ["todo"] });
    const at = items.findIndex((item) => item.key === "head:todo");
    expect([items[at + 1].key, items[at + 2].kind]).toEqual(["task-2", "head"]);
    expect(rowOf(items, "task-2")).toMatchObject({ mark: "open now", open: true });
    expect(rowOf(items, "task-2").className).toContain("tasks__row--open");
  });

  it("stands first when what narrows the list leaves it out, whether its group is open or not", () => {
    // task-9 has no label.
    const items = listWith("task-9", { query: { label: "docs", assignee: null, found: null } });
    expect(items.slice(0, 2).map(listItemKey)).toEqual(["task-9", items[1].key]);
    expect(items[1].kind).toBe("head");
  });

  it("names its team in a list of several, as nothing over it does", () => {
    const both = [...API, { id: "team-2", name: "web" }];
    expect(rowOf(listWith("task-2", { shown: both }), "task-2").line.team).toBeNull();
    expect(rowOf(listWith("task-2", { shown: both, folded: ["todo"] }), "task-2").line.team).toBe("api");
  });

  it("is where the walk goes on from", () => {
    const items = listWith("task-2", { folded: ["todo"] });
    const rows = items.filter((item) => item.kind === "row").map(listItemKey);
    const at = rows.indexOf("task-2");
    expect(at).toBeGreaterThan(0);
    expect([stepRow(items, "task-2", 1), stepRow(items, "task-2", -1)]).toEqual([rows[at + 1], rows[at - 1]]);
  });

  it("is in no group: a drag over it lights and dims nothing", () => {
    const row = rowOf(listWith("task-2", { folded: ["todo"] }), "task-2");
    const drag: DragState = { kind: "dragging", id: "task-4", x: 0, y: 0, grip: { width: 1, offsetX: 0, offsetY: 0 }, from: "blocked", targets: new Set(["todo"]), refused: new Map() };
    expect([listRowClassName(row, drag, "todo"), listRowClassName(row, drag, null)]).toEqual([row.className, row.className]);
    expect(listRowClassName(rowOf(listWith("task-2"), "task-2"), drag, "todo")).toContain("tasks__drop--over");
  });
});
