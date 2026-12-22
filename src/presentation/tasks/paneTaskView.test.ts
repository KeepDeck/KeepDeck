import { describe, expect, it } from "vitest";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { HeldBoard } from "./boardView";
import { paneTaskOf } from "./paneTaskView";
import { LAST_LIFE, heldAt } from "./published.test-support";

const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
const impl = { teamId: "team-1", role: "impl-1" };

/** The board with these tasks held by impl-1, each in the status named. */
function holding(statuses: Record<string, TaskStatus>): HeldBoard {
  const tasks = Object.entries(board.tasks).map(([uid, task]) => {
    const status = statuses[task.head.id];
    return [uid, { ...task, head: { ...task.head, assignee: status ? "impl-1" : null, status: status ?? task.head.status } }] as const;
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
    expect(view).toMatchObject({ id: "task-2", more: null, ring: { label: "In progress", decorative: true } });
    const { title } = Object.values(board.tasks).filter((task) => task.head.id === "task-2")[0].head;
    expect(view?.tip).toBe(`task-2 · In progress · ${title}`);
    expect(view?.label).toBe(`Open task-2: ${title}, In progress`);
  });

  it("is of several the one being done, then the one held up, then the one in review — and counts the rest", () => {
    const three = paneTaskOf(holding({ "task-9": "review", "task-2": "blocked", "task-5": "in-progress" }), impl);
    expect([three?.id, three?.more]).toEqual(["task-5", "+2"]);
    expect(three?.tip.split("\n").map((line) => line.split(" · ")[0])).toEqual(["task-5", "task-2", "task-9"]);
    expect(three?.label).toContain(", and 2 more under way");
    const two = paneTaskOf(holding({ "task-9": "review", "task-2": "blocked" }), impl);
    expect([two?.id, two?.more]).toEqual(["task-2", "+1"]);
  });

  it("is an epic only when that is all it has: any task goes before it, whatever their statuses", () => {
    const both = paneTaskOf(holding({ "task-1": "in-progress", "task-9": "review" }), impl);
    expect([both?.id, both?.more]).toEqual(["task-9", "+1"]);
    expect(paneTaskOf(holding({ "task-1": "in-progress" }), impl)?.id).toBe("task-1");
  });

  it("is within one status the first by the queue", () => {
    // The queue: task-9, then task-2, then task-5.
    expect(paneTaskOf(holding({ "task-2": "review", "task-5": "review", "task-9": "review" }), impl)?.id).toBe("task-9");
  });
});
