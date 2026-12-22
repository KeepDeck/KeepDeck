import { describe, expect, it } from "vitest";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { HeldBoard } from "../tasks/boardView";
import { heldAt, LAST_LIFE } from "../tasks/published.test-support";
import { holdersView, tasksHolding } from "./holders";

const BOARD = heldAt(LAST_LIFE.life, LAST_LIFE.version).board;

/** The last life's board with the heads of `changed` tasks so changed, as a
 * Delta brings them. */
function boardWith(changed: Record<string, Partial<TaskHead>>, board: HeldBoard = BOARD): HeldBoard {
  const tasks = Object.fromEntries(Object.entries(board.tasks).map(([uid, view]) => [uid, { ...view, head: { ...view.head, ...changed[view.head.id] } }]));
  return { ...board, tasks };
}
const holding = (board: HeldBoard, artifactId = "plan") => tasksHolding(board, artifactId).map(({ id }) => id);
const plan = (updated: number): Partial<TaskHead> => ({ artifacts: ["other", "plan"], updated });

describe("the tasks that hold an artifact", () => {
  it("are none, and then nothing is said; nor while no board is held", () => {
    expect(holding(BOARD)).toEqual([]);
    expect(holdersView(BOARD, "plan", false)).toBeNull();
    expect(holdersView(null, "plan", false)).toBeNull();
  });

  it("are named by key and status, the title told on the way", () => {
    const view = holdersView(boardWith({ "task-2": plan(1) }), "plan", false);
    expect(view).toMatchObject({ tasks: [{ id: "task-2", ring: { decorative: true } }], more: null });
    expect(view?.tasks[0]?.label).toBe(`Open task-2 · To do · ${view?.tasks[0]?.title}`);
  });

  it("stand open first, then closed, the newest first in each; three, then the count of the rest", () => {
    // Task-3 is cancelled and task-8 done, both newer than all the open ones.
    const board = boardWith({ "task-3": plan(90), "task-8": plan(80), "task-2": plan(10), "task-6": plan(30), "task-4": plan(20) });
    expect(holding(board)).toEqual(["task-6", "task-4", "task-2", "task-3", "task-8"]);
    const folded = holdersView(board, "plan", false);
    expect([folded?.tasks.map(({ id }) => id), folded?.more]).toEqual([["task-6", "task-4", "task-2"], { text: "+2", label: "Show 2 more tasks" }]);
    const whole = holdersView(board, "plan", true);
    expect([whole?.tasks.length, whole?.more]).toEqual([5, null]);
  });

  it("follow the heads the board sends: a detach, a move to another team, a cancel", () => {
    const board = boardWith({ "task-2": plan(10), "task-4": plan(20) });
    expect(holding(boardWith({ "task-4": { artifacts: [] } }, board))).toEqual(["task-2"]);
    expect(holding(boardWith({ "task-2": { teamId: "team-2", updated: 30 } }, board))).toEqual(["task-2", "task-4"]);
    expect(holding(boardWith({ "task-4": { status: "cancelled", updated: 40 } }, board))).toEqual(["task-2", "task-4"]);
  });
});
