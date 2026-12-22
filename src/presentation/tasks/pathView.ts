/**
 * Where the open task stands, over its title: the topmost of its parents and
 * the nearest one, what is between them behind a line of its own, and the
 * steps to the tasks beside it under the same parent. Built from the parents,
 * never from the way one came.
 */
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { parentsOf, type HeldBoard } from "./boardView";
import { subtasksOf } from "./linksView";
import { epicMarkOf, statusRing } from "./taskRowView";

/** The path as a place a link was pressed in, beside the card's rows
 * (`cardRowKey`). */
export const PATH_ROW_KEY = "path";

export interface PathParent {
  id: string;
  title: string;
  className: string;
  ring: StatusRingProps;
  /** How far the tasks under it have come, `2/5`: of the nearest one, whose
   * list the steps go through. */
  count: { text: string; label: string } | null;
}

/** A step to a task beside this one; `to` is null with none that way. */
export interface PathStep {
  tip: string;
  to: string | null;
}

export interface PathView {
  label: string;
  /** Topmost first, never empty. */
  parents: PathParent[];
  previous: PathStep;
  next: PathStep;
}

/** What shows the whole path, or folds it again. */
export interface PathFold {
  words: string;
  open: boolean;
}

/** A line of the path as it is drawn. */
export interface PathLine {
  key: string;
  className: string;
  fold: PathFold | null;
  parent: PathParent | null;
}

const WORDS = {
  label: "Parents",
  more: (parents: number) => `${parents} more`,
  less: "Show less",
  previous: "Previous open subtask",
  next: "Next open subtask",
};

/** The path of `task`; null for one under nothing. */
export function pathViewOf(task: TaskView, board: HeldBoard): PathView | null {
  const parents = parentsOf(board, task);
  if (parents.length === 0) return null;
  const nearest = parents[parents.length - 1];
  const { open, closed } = subtasksOf(board, nearest.head.id);
  // A closed task steps from before the open ones: who closes one after
  // another goes on to the next that is left.
  const beside = [...closed.filter((one) => one.head.id === task.head.id), ...open];
  const here = beside.findIndex((one) => one.head.id === task.head.id);
  const step = (words: string, to: TaskView | undefined): PathStep => ({ tip: to ? `${words}: ${to.head.id} · ${to.head.title}` : words, to: to?.head.id ?? null });
  return {
    label: WORDS.label,
    parents: parents.map((parent) => parentLine(parent, parent === nearest)),
    previous: step(WORDS.previous, beside[here - 1]),
    next: step(WORDS.next, beside[here + 1]),
  };
}

function parentLine({ head, facts }: TaskView, nearest: boolean): PathParent {
  const mark = nearest && facts.epicTasks !== null ? epicMarkOf(facts.epicTasks) : null;
  return {
    id: head.id,
    title: head.title,
    className: `tasks__path-open tasks__path-open--${head.status}`,
    ring: statusRing(head.status),
    count: mark && { text: mark.count, label: mark.label },
  };
}

/** The line that folds is one and the same in both, so the keyboard stays on
 * it as it is pressed. */
const FOLD_KEY = "fold";

/** The path's lines: the topmost parent and the nearest, or, `whole`, each of
 * them in one flat list. */
export function pathLines({ parents }: PathView, whole: boolean): PathLine[] {
  const line = (parent: PathParent): PathLine => ({ key: parent.id, className: "tasks__path-line", fold: null, parent });
  const between = parents.length - 2;
  if (between < 0) return parents.map(line);
  const nearest = parents[parents.length - 1];
  if (between === 0) return [line(parents[0]), { ...line(nearest), className: "tasks__path-line tasks__path-line--under" }];
  const fold = (words: string, parent: PathParent | null): PathLine => ({ key: FOLD_KEY, className: "tasks__path-line", fold: { words, open: whole }, parent });
  return whole ? [...parents.map(line), fold(WORDS.less, null)] : [line(parents[0]), fold(WORDS.more(between), nearest)];
}
