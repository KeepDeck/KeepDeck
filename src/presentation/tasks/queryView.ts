/**
 * What the tracker shows of a team's tasks, and in what order — ONE set
 * and ONE order for the list. A filter is a reading posture: held for the
 * dialog's life, never stored.
 */
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { BOARD_ORDER } from "./words";

export interface TaskQuery {
  /** Only the tasks carrying this label; null for any. */
  label: string | null;
}

export const NO_QUERY: TaskQuery = { label: null };

export function matchesQuery(task: { labels: readonly string[] }, query: TaskQuery): boolean {
  return query.label === null || task.labels.includes(query.label);
}

/**
 * The order within one status, as the board publishes it: open work in the
 * order of the team's `queue` (its keys, the next to hand out first),
 * closed work newest first, the way a history does.
 */
export function compareViewsInStatus(status: TaskStatus, open: readonly TaskStatus[], queue: readonly string[]): (a: TaskView, b: TaskView) => number {
  if (!open.includes(status)) return (a, b) => newestFirst(a.head, b.head);
  const rank = new Map(queue.map((key, at) => [key, at]));
  const at = (view: TaskView) => rank.get(view.head.id) ?? queue.length;
  return (a, b) => at(a) - at(b) || a.head.id.localeCompare(b.head.id);
}

/** The order of an epic's tasks, in the list and on its card: by the list's
 * groups, then as within one status. */
export function byGroupThenQueue(open: readonly TaskStatus[], queue: readonly string[]): (a: TaskView, b: TaskView) => number {
  const within = new Map(BOARD_ORDER.map((status) => [status, compareViewsInStatus(status, open, queue)]));
  return (a, b) =>
    BOARD_ORDER.indexOf(a.head.status) - BOARD_ORDER.indexOf(b.head.status) || (within.get(a.head.status)?.(a, b) ?? 0);
}

/** Newest first, the way a history reads; the key breaks a tie. */
function newestFirst(a: { updated: number; id: string }, b: { updated: number; id: string }): number {
  return b.updated - a.updated || a.id.localeCompare(b.id);
}

/** A task's labels as its row shows them: the one the list is narrowed to
 * first, where a narrow row still shows it. */
export function labelsUnder(labels: readonly string[], query: TaskQuery): readonly string[] {
  const { label } = query;
  return label === null || !labels.includes(label) ? labels : [label, ...labels.filter((other) => other !== label)];
}

/** Whether the query leaves anything out. */
export function narrows(query: TaskQuery): boolean {
  return query.label !== null;
}

/** Whether the query narrows to nothing: something narrows, and no task
 * of the team gets through — said in words, not left as six zeros. */
export function findsNothing(tasks: readonly { labels: readonly string[] }[], query: TaskQuery): boolean {
  return narrows(query) && !tasks.some((task) => matchesQuery(task, query));
}

export const QUERY_WORDS = {
  nothing: { title: "No task matches", hint: "Clear the filter in the toolbar to see every task" },
  add: "+ filter",
  /** The chip that narrows the view to a label, and clears it. */
  chip: (label: string) => `label: ${label} ✕`,
  /** The chip's name: what it shows first, then what a press does. */
  clearLabel: (label: string) => `label: ${label}, show every label`,
  /** The labels a narrow row folds, behind their count. */
  moreLabels: (labels: readonly string[]) => `${labels.length} more ${labels.length === 1 ? "label" : "labels"}: ${labels.join(", ")}`,
  /** A label on a row, a press of which narrows the view to it. */
  pickLabel: (label: string) => `Filter by label ${label}`,
} as const;

export interface QueryToolbarView {
  /** The label narrowing the view, as a chip that clears it — null while
   * none does. A label is picked by clicking it on a row, or by `add`. */
  label: { text: string; clear: string } | null;
  /** The button that opens the pick of a filter: while none narrows the
   * view, and the team has a label to narrow it to. */
  add: string | null;
}

/** The filters as the toolbar draws them, on a team with `labels`. */
export function queryToolbarView(query: TaskQuery, labels: readonly unknown[]): QueryToolbarView {
  return {
    add: query.label === null && labels.length > 0 ? QUERY_WORDS.add : null,
    label: query.label === null ? null : { text: QUERY_WORDS.chip(query.label), clear: QUERY_WORDS.clearLabel(query.label) },
  };
}

/** The query after a label is clicked: that label — or none, when it is
 * the one already narrowing the view. */
export function withLabel(query: TaskQuery, label: string | null): TaskQuery {
  return { ...query, label: label === query.label ? null : label };
}
