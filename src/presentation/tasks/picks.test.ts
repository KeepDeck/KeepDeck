import { describe, expect, it } from "vitest";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { PaletteView } from "./palette";
import { artifactPick, blockerPick, epicTaskPick } from "./picks";
import { statusRing } from "./taskRowView";

const task = (id: string, assignee: string | null = null, status: TaskStatus = "todo") => ({ id, title: `Title of ${id}`, status, assignee });
const shape = (view: PaletteView) => view.sections.map((section) => [section.title, section.items.map((row) => row.value)]);

describe("the tasks a blocker link is picked from", () => {
  const none = () => false;

  it("stand as linked, of the same epic, and the rest of the team", () => {
    const view = blockerPick("task-1", "blocked-by", { chosen: [task("task-2")], offered: [task("task-3"), task("task-4")] }, (id) => id === "task-4", "Person");
    expect(shape(view)).toEqual([
      ["Waits on", ["task-2"]],
      ["In the same epic", ["task-4"]],
      ["The rest of the team", ["task-3"]],
    ]);
    expect(view.sections.map((section) => section.items[0].chosen)).toEqual([true, false, false]);
    expect(view.several).toBe(true);
  });

  it("stand alone under the team's name with nothing before them", () => {
    expect(shape(blockerPick("task-1", "blocks", { chosen: [], offered: [task("task-3")] }, none, "Person"))).toEqual([["The team's tasks", ["task-3"]]]);
  });

  it("name each its number, its title and who has it, the ring saying the status", () => {
    const rows = blockerPick("task-1", "blocks", { chosen: [], offered: [task("task-3", "impl-1", "review"), task("task-4")] }, none, "Person").sections[0].items;
    expect(rows[0]).toEqual({ value: "task-3", key: "task-3", name: "Title of task-3", aside: "impl-1", ring: statusRing("review"), chosen: false });
    expect(rows[1].aside).toBe("unassigned");
  });

  it("hold a task once, when the board's answer is older than the link", () => {
    const view = blockerPick("task-1", "blocked-by", { chosen: [task("task-2")], offered: [task("task-2"), task("task-3")] }, none, "Person");
    expect(shape(view)).toEqual([["Waits on", ["task-2"]], ["The rest of the team", ["task-3"]]]);
  });

  it("say what was looked for, and before the board answered that it is read", () => {
    const read = blockerPick("task-1", "blocked-by", { chosen: [], offered: [] }, none, "Person");
    expect(read.empty("telegram")).toContain("No task matches “telegram”");
    expect(read.empty("")).toContain("No task to choose");
    const unread = blockerPick("task-1", "blocked-by", { chosen: [task("task-2")], offered: null }, none, "Person");
    expect([unread.read, unread.empty("x")]).toEqual([false, "Loading…"]);
  });
});

describe("the tasks an epic takes", () => {
  it("stand as in it, and without an epic", () => {
    const view = epicTaskPick("task-9", { chosen: [task("task-2", null, "done")], offered: [task("task-3")] }, "Person");
    expect(shape(view)).toEqual([["In the epic", ["task-2"]], ["Without an epic", ["task-3"]]]);
  });
});

describe("the artifacts a task takes", () => {
  const registry = [{ id: "new", title: "New one" }, { id: "plain", title: "plain" }, { id: "old", title: "Old one" }];

  it("stand as attached, in the task's order, and the workspace's others in the registry's", () => {
    const view = artifactPick("task-1", ["old", "gone"], registry);
    expect(shape(view)).toEqual([["Attached", ["old", "gone"]], ["The workspace's artifacts", ["new", "plain"]]]);
    // Its slug beside its title, and found by it; once where they are one.
    expect(view.sections[1].items.map((row) => [row.name, row.aside, row.also])).toEqual([["New one", "new", "new"], ["plain", undefined, "plain"]]);
    expect(view.sections[0].items[1].name).toBe("gone");
  });

  it("are not read until the registry is", () => {
    expect(artifactPick("task-1", [], null).read).toBe(false);
    expect(artifactPick("task-1", [], registry).empty("zzz")).toBe("No artifact matches “zzz”");
  });
});
