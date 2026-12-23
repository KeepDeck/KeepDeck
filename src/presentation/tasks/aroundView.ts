/**
 * What stands around a task, for a jump from it to the next: its parents,
 * what it waits on, itself and with a parent, the tasks under it and those it lets go, each named by
 * what it is to it.
 */
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { parentsOf, viewsOf, type HeldBoard } from "./boardView";
import { holdOf } from "./holdView";
import { inLinkOrder, subtasksOf } from "./linksView";

/** A task, and what it is to the one it stands around. */
export interface Around {
  task: TaskView;
  as: string;
}

/** How many of them the spotlight shows. */
export const AROUND_ROWS = 6;

const WORDS = {
  parent: "parent",
  waits: "waits on",
  parentWaits: "parent waits on",
  subtask: "subtask",
  above: "above",
  unblocks: "unblocks",
  sameParent: "same parent",
};

/** What is around `open`, the nearest to its work first. The closed ones
 * among its links are left out, and a task that is several things to it
 * stands once, as the first of them. */
export function aroundOf(board: HeldBoard, open: TaskView): Around[] {
  const parents = parentsOf(board, open).reverse();
  const { waits, parent: held } = holdOf(board, open);
  const linked = (keys: readonly string[]) => inLinkOrder(board, viewsOf(board, keys)).open;
  const all = [
    ...as(WORDS.parent, parents.slice(0, 1)),
    ...as(WORDS.waits, linked(waits)),
    ...as(WORDS.parentWaits, linked(held?.blockers ?? [])),
    ...as(WORDS.subtask, subtasksOf(board, open.head.id).open),
    ...as(WORDS.above, parents.slice(1)),
    ...as(WORDS.unblocks, linked(open.facts.unblocks)),
  ];
  const seen = new Set([open.head.uid]);
  return all.filter(({ task: { head } }) => !seen.has(head.uid) && seen.add(head.uid));
}

function as(word: string, tasks: readonly TaskView[]): Around[] {
  return tasks.map((task) => ({ task, as: word }));
}

/** What `task` is to `open` when it is one of its near relatives, a subtask of
 * it or of its parent, closed ones too; null for any other. `near`: the lower,
 * the nearer. */
export function relativeOf(open: TaskView, task: TaskView): { as: string; near: number } | null {
  if (task.head.uid === open.head.uid || task.facts.epic === null) return null;
  if (task.facts.epic === open.head.id) return { as: WORDS.subtask, near: 0 };
  return task.facts.epic === open.facts.epic ? { as: WORDS.sameParent, near: 1 } : null;
}
