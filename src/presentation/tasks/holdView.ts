/**
 * What holds a task, as every place that says it reads it: its row, its card,
 * a glance at it, the heading of a folded group, the tasks around it.
 */
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { HeldBoard } from "./boardView";

export interface Hold {
  /** The open tasks it waits on, in board order. */
  waits: readonly string[];
}

/** What holds `task` now. A closed one waits on nothing, whatever became of
 * its blockers. */
export function holdOf(board: HeldBoard, { head, facts }: TaskView): Hold {
  return { waits: board.facts.open.includes(head.status) ? facts.openBlockers : [] };
}
