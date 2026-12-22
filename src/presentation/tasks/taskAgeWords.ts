import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import { formatAge, isJustNow } from "../../domain/usage";
import type { HeldBoard } from "./boardView";
import { momentOf } from "./moment";
import { STATUS_LABEL, authorName } from "./words";

/** How long a task has stood in its status, as its row says it. */
export interface TaskAge {
  /** `3d`; `now` in its first minute. */
  text: string;
  /** Its tip: how long and where, who brought it there and when, and the
   * last thing that happened to it. */
  lines: readonly string[];
  /** The tip whole, for a reader. */
  said: string;
}

/** The last move under each epic of a board, by the epic's key: of its
 * tasks, the one that moved last. A task that never moved made none. */
export type LastMoves = ReadonlyMap<string, TaskHead>;

/** Found once for a board: a row that looked for its own would read the
 * whole board for each epic. */
export function lastMovesOf(board: Pick<HeldBoard, "tasks">): LastMoves {
  const last = new Map<string, TaskHead>();
  for (const { head, facts } of Object.values(board.tasks)) {
    if (facts.epic === null || head.moved.created) continue;
    const other = last.get(facts.epic);
    if (other === undefined || head.moved.at > other.moved.at) last.set(facts.epic, head);
  }
  return last;
}

/** A task's age, from its last move and not its last edit. An epic, which
 * seldom moves itself, tells the last move of the work under it in place of
 * its own last change. */
export function taskAgeWords(task: TaskHead, lastMoves: LastMoves, now: number): TaskAge {
  const { at, by, created } = task.moved;
  const text = formatAge(at, now, "bare");
  const status = STATUS_LABEL[task.status];
  const under = task.kind === "epic" ? lastMoves.get(task.id) : undefined;
  const lines = [
    isJustNow(at, now) ? `${status} for less than a minute` : `${status} for ${text}`,
    `${created ? "created" : "moved"} by ${authorName(by)}, ${momentOf(at, now).date}`,
    under === undefined
      ? `last change ${momentOf(task.updated, now).said}`
      : `${under.id} moved to ${STATUS_LABEL[under.status]} ${momentOf(under.moved.at, now).age}`,
  ];
  return { text, lines, said: lines.join("; ") };
}
