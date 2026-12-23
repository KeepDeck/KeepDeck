import { describe, expect, it } from "vitest";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { present } from "@keepdeck/plugin-api/testing";
import { taskByKey, type HeldBoard } from "./boardView";
import { progressOf } from "./taskRowView";
import { paneTaskOf } from "./paneTaskView";
import { LAST_LIFE, heldAt } from "./published.test-support";

const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
const impl = { teamId: "team-1", role: "impl-1" };

/** The board with these tasks held by impl-1, each in the status named, and
 * work under way under those of `below`. */
function holding(statuses: Record<string, TaskStatus>, below: readonly string[] = []): HeldBoard {
  const tasks = Object.entries(board.tasks).map(([uid, task]) => {
    const status = statuses[task.head.id];
    return [uid, { ...task, head: { ...task.head, assignee: status ? "impl-1" : null, status: status ?? task.head.status }, facts: { ...task.facts, underWayBelow: below.includes(task.head.id) } }] as const;
  });
  return { ...board, tasks: Object.fromEntries(tasks) };
}

describe("the task a pane's agent is on", () => {
  it("is none with no board held, for a role that holds none, and for one whose tasks are not under way", () => {
    expect(paneTaskOf(null, impl)).toBeNull();
    expect(paneTaskOf(board, { ...impl, role: "lead" })).toBeNull();
    // Its own, but queued, parked or closed.
    expect(paneTaskOf(holding({ "task-2": "todo", "task-5": "backlog", "task-8": "done" }), impl)).toBeNull();
    // The same role on another team holds nothing of this one's.
    expect(paneTaskOf(board, { ...impl, teamId: "team-2" })).toBeNull();
  });

  it("is the one it has under way, with its ring and its title in the tip", () => {
    const view = paneTaskOf(holding({ "task-2": "in-progress" }), impl);
    expect(view).toMatchObject({ id: "task-2", more: null, box: null, ring: { label: "In progress", decorative: true } });
    const { title } = Object.values(board.tasks).filter((task) => task.head.id === "task-2")[0].head;
    expect(view?.tip).toEqual([`task-2 · In progress · ${title}`]);
    expect(view?.label).toBe(`Open task-2: ${title}, In progress`);
  });

  it("is of several the one being done, then the one held up, then the one in review — and counts the rest", () => {
    const three = paneTaskOf(holding({ "task-9": "review", "task-2": "blocked", "task-5": "in-progress" }), impl);
    expect([three?.id, three?.more]).toEqual(["task-5", { text: "+2", label: "2 more under way" }]);
    expect(three?.tip.map((line) => line.split(" · ")[0])).toEqual(["task-5", "task-2", "task-9"]);
    const two = paneTaskOf(holding({ "task-9": "review", "task-2": "blocked" }), impl);
    expect([two?.id, two?.more?.text]).toEqual(["task-2", "+1"]);
  });

  it("lists all of several in its box, the one named first, each with its ring and how far its subtasks have come", () => {
    const { head, rows } = present(paneTaskOf(holding({ "task-9": "review", "task-1": "in-progress", "task-5": "blocked" }), impl)?.box, "the box");
    expect(head).toBe("3 tasks under way");
    expect(rows.map(({ id, ring, holder }) => [id, ring.label, holder])).toEqual([
      ["task-1", "In progress", null],
      ["task-5", "Blocked", null],
      ["task-9", "Review", null],
    ]);
    expect(rows.map(({ id, title }) => title === present(taskByKey(board, id), id).head.title)).toEqual([true, true, true]);
    expect(rows.map(({ progress }) => progress)).toEqual([progressOf(present(taskByKey(board, "task-1"), "task-1").facts), null, null]);
  });

  it("is a parent last while work under it is under way, and as any other task once none is", () => {
    const both = { "task-1": "in-progress", "task-9": "review" } as const;
    const waits = paneTaskOf(holding(both, ["task-1"]), impl);
    expect([waits?.id, waits?.more?.text]).toEqual(["task-9", "+1"]);
    expect(paneTaskOf(holding({ "task-1": "in-progress" }, ["task-1"]), impl)?.id, "all it holds").toBe("task-1");
    expect(paneTaskOf(holding(both), impl)?.id, "it has tasks under it, none under way").toBe("task-1");
  });

  it("says of one with subtasks how many are done, on its line, in its tip and to a reader", () => {
    const parent = paneTaskOf(holding({ "task-1": "in-progress" }), impl);
    const progress = present(progressOf(present(taskByKey(board, "task-1"), "task-1").facts), "its subtasks");
    const { count, summary } = progress;
    expect(parent?.progress).toEqual(progress);
    expect(paneTaskOf(holding({ "task-2": "in-progress" }), impl)?.progress).toBeNull();
    expect(parent?.tip[0]).toMatch(new RegExp(`^task-1 · In progress · ${count} · `));
    expect(parent?.label).toMatch(new RegExp(`, In progress, ${summary}$`));
  });

  it("is within one status the first by the queue", () => {
    // The queue: task-9, then task-2, then task-5.
    expect(paneTaskOf(holding({ "task-2": "review", "task-5": "review", "task-9": "review" }), impl)?.id).toBe("task-9");
  });
});
